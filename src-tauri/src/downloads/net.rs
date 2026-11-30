//! Politique réseau des téléchargements : seules les adresses publiques sont joignables.
//!
//! Défense en profondeur :
//! 1. validation syntaxique de l'URL (schéma, identifiants, hôte) ;
//! 2. hôtes donnés en IP littérale vérifiés directement ;
//! 3. noms d'hôte résolus par [`GuardedResolver`] : toute adresse non publique est écartée,
//!    et la connexion n'utilise que les adresses validées (pas de seconde résolution, donc
//!    pas de contournement par « DNS rebinding ») ;
//! 4. chaque redirection repasse par 1–3 (suivi manuel, voir `http.rs`).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use url::{Host, Url};

use super::DownloadError;

pub const MAX_URL_LEN: usize = 2048;

#[derive(Debug, Clone, Copy, Default)]
pub struct NetPolicy {
    /// Autorise 127.0.0.0/8 et ::1. **Tests uniquement** : jamais activé par l'application.
    pub allow_loopback: bool,
}

/// `true` si l'adresse est routable publiquement (ni locale, ni privée, ni réservée).
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => is_public_v6(v6),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || a == 0                                  // 0.0.0.0/8 « ce réseau »
        || (a == 100 && (64..=127).contains(&b))   // 100.64.0.0/10 CGNAT
        || (a == 192 && b == 0 && c == 0)          // 192.0.0.0/24 IETF
        || (a == 198 && (b == 18 || b == 19))      // 198.18.0.0/15 tests de performance
        || a >= 240) // 240.0.0.0/4 réservé
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    // Adresses IPv4 encapsulées : on juge l'adresse IPv4 contenue.
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_v4(v4);
    }
    let s = ip.segments();
    if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
        // NAT64 64:ff9b::/96
        return is_public_v4(Ipv4Addr::new((s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8));
    }
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        || (s[0] & 0xfe00) == 0xfc00 // fc00::/7 adresses locales uniques
        || (s[0] & 0xffc0) == 0xfe80 // fe80::/10 lien local
        || (s[0] & 0xffc0) == 0xfec0 // fec0::/10 site local (obsolète)
        || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
        || (s[0] == 0x0100 && s[1..4] == [0, 0, 0]) // 100::/64 rejet
        || s[..6] == [0, 0, 0, 0, 0, 0]) // ::/96 IPv4-compatible (obsolète)
}

pub fn ip_allowed(ip: IpAddr, policy: NetPolicy) -> bool {
    is_public_ip(ip) || (policy.allow_loopback && ip.is_loopback())
}

/// Valide une URL saisie par l'utilisateur ou reçue dans une redirection.
pub fn validate_url(raw: &str, policy: NetPolicy) -> Result<Url, DownloadError> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(DownloadError::InvalidUrl("adresse vide".into()));
    }
    if raw.len() > MAX_URL_LEN {
        return Err(DownloadError::InvalidUrl("adresse trop longue".into()));
    }
    let url = Url::parse(raw).map_err(|e| DownloadError::InvalidUrl(format!("adresse mal formée ({e})")))?;
    check_url(&url, policy)?;
    Ok(url)
}

pub fn check_url(url: &Url, policy: NetPolicy) -> Result<(), DownloadError> {
    match url.scheme() {
        "http" | "https" => {}
        s => return Err(DownloadError::InvalidUrl(format!("protocole « {s} » non autorisé (http ou https uniquement)"))),
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(DownloadError::InvalidUrl("les identifiants dans l'adresse ne sont pas acceptés".into()));
    }
    match url.host() {
        None => Err(DownloadError::InvalidUrl("hôte manquant".into())),
        Some(Host::Ipv4(ip)) if !ip_allowed(IpAddr::V4(ip), policy) => Err(DownloadError::Blocked(ip.to_string())),
        Some(Host::Ipv6(ip)) if !ip_allowed(IpAddr::V6(ip), policy) => Err(DownloadError::Blocked(ip.to_string())),
        Some(Host::Domain(d)) => {
            let d = d.trim_end_matches('.').to_ascii_lowercase();
            let local = d == "localhost" || d.ends_with(".localhost") || d.ends_with(".local") || d.ends_with(".internal")
                || !d.contains('.');
            if local && !(policy.allow_loopback && d == "localhost") {
                return Err(DownloadError::Blocked(d));
            }
            Ok(())
        }
        Some(_) => Ok(()),
    }
}

/// Résolveur DNS qui ne renvoie que des adresses autorisées.
#[derive(Debug, Clone, Copy)]
pub struct GuardedResolver {
    pub policy: NetPolicy,
}

impl Resolve for GuardedResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let policy = self.policy;
        Box::pin(async move {
            let host = name.as_str().to_string();
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            let allowed: Vec<SocketAddr> = addrs.iter().copied().filter(|a| ip_allowed(a.ip(), policy)).collect();
            if allowed.is_empty() {
                let e: Box<dyn std::error::Error + Send + Sync> = if addrs.is_empty() {
                    format!("{host} : aucune adresse").into()
                } else {
                    format!("{host} pointe vers une adresse locale ou privée (refusé)").into()
                };
                return Err(e);
            }
            Ok(Box::new(allowed.into_iter()) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn classifies_ip_ranges() {
        for p in ["8.8.8.8", "1.1.1.1", "151.101.1.69", "2606:4700::1111", "2a00:1450:4007:80e::200e"] {
            assert!(is_public_ip(ip(p)), "{p} devrait être public");
        }
        for p in [
            "127.0.0.1", "10.1.2.3", "172.16.0.1", "172.31.255.255", "192.168.1.1", "169.254.169.254", "0.0.0.0",
            "0.1.2.3", "100.64.0.1", "100.127.255.255", "192.0.0.8", "192.0.2.1", "198.18.0.1", "198.51.100.2",
            "203.0.113.9", "224.0.0.1", "239.255.255.250", "240.0.0.1", "255.255.255.255", "::1", "::", "fc00::1",
            "fd12:3456::1", "fe80::1", "ff02::1", "2001:db8::1", "::ffff:127.0.0.1", "::ffff:192.168.0.1",
            "64:ff9b::a00:1", "::127.0.0.1",
        ] {
            assert!(!is_public_ip(ip(p)), "{p} devrait être bloqué");
        }
        assert!(is_public_ip(ip("::ffff:8.8.8.8")));
        assert!(is_public_ip(ip("64:ff9b::808:808")));
        assert!(is_public_ip(ip("172.32.0.1")) && is_public_ip(ip("100.128.0.1")));
    }

    #[test]
    fn validates_urls() {
        let p = NetPolicy::default();
        assert!(validate_url("https://example.com/v.mp4", p).is_ok());
        assert!(validate_url("  http://cdn.example.org:8080/a/b.webm?x=1  ", p).is_ok());
        for bad in [
            "",
            "example.com/v.mp4",
            "ftp://example.com/v.mp4",
            "file:///C:/Windows/win.ini",
            "javascript:alert(1)",
            "https://user:pass@example.com/v.mp4",
            "http://127.0.0.1/v.mp4",
            "http://[::1]/v.mp4",
            "http://localhost/v.mp4",
            "http://foo.localhost/v.mp4",
            "http://printer.local/v.mp4",
            "http://intranet/v.mp4",
            "http://192.168.1.10/v.mp4",
            "http://169.254.169.254/latest/meta-data",
            "http://0x7f000001/v.mp4",
            "http://2130706433/v.mp4",
            "http://[::ffff:10.0.0.1]/v.mp4",
        ] {
            assert!(validate_url(bad, p).is_err(), "« {bad} » devrait être refusée");
        }
        assert!(validate_url(&format!("https://e.com/{}", "a".repeat(3000)), p).is_err());
    }

    #[test]
    fn loopback_only_with_test_policy() {
        let t = NetPolicy { allow_loopback: true };
        assert!(validate_url("http://127.0.0.1:8080/v.mp4", t).is_ok());
        assert!(validate_url("http://10.0.0.1/v.mp4", t).is_err(), "le privé reste bloqué en test");
    }

    #[tokio::test]
    async fn resolver_rejects_names_pointing_to_private_addresses() {
        let r = GuardedResolver { policy: NetPolicy::default() };
        let err = r.resolve("localhost".parse().unwrap()).await.err().expect("refusé");
        assert!(err.to_string().contains("refusé"), "{err}");
    }
}
