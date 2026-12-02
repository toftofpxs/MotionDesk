//! Utilisation GPU via les compteurs de performance Windows (PDH, Windows 10 1709+).
//!
//! Même source que le Gestionnaire des tâches :
//! * `\GPU Engine(*)\Utilization Percentage`, instances `pid_<PID>_luid_…_eng_<N>_engtype_<TYPE>` ;
//! * `\GPU Process Memory(*)\Dedicated Usage`, instances `pid_<PID>_luid_…`.
//!
//! Utilisation d'un moteur = somme des processus ; utilisation globale = moteur le plus chargé.

use std::collections::HashMap;

use serde::Serialize;
use windows::core::w;
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_FMT_LARGE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
};

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GpuUsage {
    /// Utilisation globale du GPU (moteur le plus chargé), en %.
    pub system_percent: f64,
    /// Utilisation par MotionDesk (moteur le plus chargé par ce processus), en %.
    pub process_percent: f64,
    /// Moteur de décodage vidéo utilisé par MotionDesk, en %.
    pub process_video_decode_percent: f64,
    /// Mémoire GPU dédiée utilisée par MotionDesk, en octets.
    pub process_dedicated_bytes: Option<u64>,
}

/// Extrait le PID et le type de moteur d'un nom d'instance PDH.
pub fn parse_instance(name: &str) -> Option<(u32, Option<&str>)> {
    let rest = name.strip_prefix("pid_")?;
    let pid = rest.split('_').next()?.parse().ok()?;
    let engtype = name.find("_engtype_").map(|i| &name[i + "_engtype_".len()..]);
    Some((pid, engtype))
}

/// Agrège des échantillons (instance, valeur) selon la méthode du Gestionnaire des tâches.
pub fn aggregate(samples: &[(String, f64)], pid: u32) -> (f64, f64, f64) {
    let mut per_engine_all: HashMap<String, f64> = HashMap::new();
    let mut per_engine_me: HashMap<String, f64> = HashMap::new();
    for (inst, v) in samples {
        let Some((p, Some(engtype))) = parse_instance(inst) else { continue };
        // Clé : moteur physique (luid + eng_N), indépendamment du processus.
        let engine = inst.split_once("_luid_").map(|(_, r)| r).unwrap_or(inst).to_string();
        *per_engine_all.entry(engine.clone()).or_default() += v;
        if p == pid {
            *per_engine_me.entry(format!("{engine}|{engtype}")).or_default() += v;
        }
    }
    let system = per_engine_all.values().copied().fold(0.0, f64::max).min(100.0);
    let me = per_engine_me.values().copied().fold(0.0, f64::max).min(100.0);
    let decode = per_engine_me
        .iter()
        .filter(|(k, _)| k.ends_with("|VideoDecode"))
        .map(|(_, v)| *v)
        .fold(0.0, f64::max)
        .min(100.0);
    (system, me, decode)
}

pub struct GpuSampler {
    query: PDH_HQUERY,
    engine: PDH_HCOUNTER,
    memory: Option<PDH_HCOUNTER>,
    primed: bool,
}

// SAFETY: la requête PDH n'est utilisée que sous le Mutex de l'échantillonneur.
unsafe impl Send for GpuSampler {}

impl GpuSampler {
    /// `None` si les compteurs GPU ne sont pas disponibles sur ce système.
    pub fn new() -> Option<Self> {
        // SAFETY: handles PDH créés et fermés par cet objet.
        unsafe {
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(None, 0, &mut query) != 0 {
                return None;
            }
            let mut engine = PDH_HCOUNTER::default();
            if PdhAddEnglishCounterW(query, w!("\\GPU Engine(*)\\Utilization Percentage"), 0, &mut engine) != 0 {
                let _ = PdhCloseQuery(query);
                return None;
            }
            let mut mem = PDH_HCOUNTER::default();
            let memory = (PdhAddEnglishCounterW(query, w!("\\GPU Process Memory(*)\\Dedicated Usage"), 0, &mut mem) == 0)
                .then_some(mem);
            let _ = PdhCollectQueryData(query);
            Some(Self { query, engine, memory, primed: false })
        }
    }

    fn read(counter: PDH_HCOUNTER, large: bool) -> Vec<(String, f64)> {
        // SAFETY: protocole PDH en deux appels (taille puis données) dans un tampon aligné.
        unsafe {
            let fmt = if large { PDH_FMT_LARGE } else { PDH_FMT_DOUBLE };
            let (mut size, mut count) = (0u32, 0u32);
            let rc = PdhGetFormattedCounterArrayW(counter, fmt, &mut size, &mut count, None);
            if rc != PDH_MORE_DATA || size == 0 {
                return Vec::new();
            }
            let item = std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            let mut buf: Vec<PDH_FMT_COUNTERVALUE_ITEM_W> = Vec::with_capacity((size as usize).div_ceil(item) + 1);
            let items = buf.as_mut_ptr();
            if PdhGetFormattedCounterArrayW(counter, fmt, &mut size, &mut count, Some(items)) != 0 {
                return Vec::new();
            }
            (0..count as usize)
                .filter_map(|i| {
                    let it = &*items.add(i);
                    if it.FmtValue.CStatus != 0 {
                        return None;
                    }
                    let name = it.szName.to_string().ok()?;
                    let v = if large { it.FmtValue.Anonymous.largeValue as f64 } else { it.FmtValue.Anonymous.doubleValue };
                    Some((name, v))
                })
                .collect()
        }
    }

    /// Nouvel échantillon. Le premier appel n'a pas de référence : `None`.
    pub fn sample(&mut self, pid: u32) -> Option<GpuUsage> {
        // SAFETY: requête ouverte.
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return None;
        }
        if !self.primed {
            self.primed = true;
            return None;
        }
        let (system, me, decode) = aggregate(&Self::read(self.engine, false), pid);
        let mem = self.memory.map(|c| {
            Self::read(c, true)
                .iter()
                .filter(|(n, _)| parse_instance(n).is_some_and(|(p, _)| p == pid))
                .map(|(_, v)| *v as u64)
                .sum()
        });
        Some(GpuUsage {
            system_percent: system,
            process_percent: me,
            process_video_decode_percent: decode,
            process_dedicated_bytes: mem,
        })
    }
}

impl Drop for GpuSampler {
    fn drop(&mut self) {
        // SAFETY: requête ouverte par `new`.
        unsafe {
            let _ = PdhCloseQuery(self.query);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_instances() {
        let n = "pid_1234_luid_0x00000000_0x0000C5E4_phys_0_eng_3_engtype_VideoDecode";
        assert_eq!(parse_instance(n), Some((1234, Some("VideoDecode"))));
        assert_eq!(parse_instance("pid_42_luid_0x0_0x1_phys_0"), Some((42, None)));
        assert_eq!(parse_instance("_Total"), None);
    }

    #[test]
    fn aggregates_like_task_manager() {
        let s = |pid: u32, eng: u32, t: &str, v: f64| (format!("pid_{pid}_luid_0x0_0x1_phys_0_eng_{eng}_engtype_{t}"), v);
        let samples = vec![s(1, 0, "3D", 20.0), s(2, 0, "3D", 30.0), s(1, 3, "VideoDecode", 15.0), s(2, 5, "Copy", 5.0)];
        let (system, me, decode) = aggregate(&samples, 1);
        assert_eq!(system, 50.0, "moteur 3D : 20 + 30");
        assert_eq!(me, 20.0);
        assert_eq!(decode, 15.0);
    }

    #[test]
    fn samples_real_counters_when_available() {
        let Some(mut g) = GpuSampler::new() else {
            eprintln!("compteurs GPU indisponibles");
            return;
        };
        assert!(g.sample(std::process::id()).is_none(), "premier échantillon = référence");
        std::thread::sleep(std::time::Duration::from_millis(300));
        let u = g.sample(std::process::id()).expect("échantillon");
        println!("{u:?}");
        assert!((0.0..=100.0).contains(&u.system_percent));
    }
}
