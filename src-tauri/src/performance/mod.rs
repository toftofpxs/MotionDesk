//! Mesures réelles des ressources du processus MotionDesk (aucune valeur estimée).

use std::time::Instant;

use serde::Serialize;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryUsage {
    /// Mémoire physique utilisée (working set), en octets.
    pub working_set: u64,
    /// Mémoire privée allouée (commit), en octets.
    pub private_bytes: u64,
}

pub fn memory() -> Option<MemoryUsage> {
    let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
    c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: structure EX correctement dimensionnée, pseudo-handle du processus courant.
    unsafe {
        GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb).ok()?;
    }
    Some(MemoryUsage { working_set: c.WorkingSetSize as u64, private_bytes: c.PrivateUsage as u64 })
}

fn filetime_100ns(t: FILETIME) -> u64 {
    ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64
}

/// Temps CPU total (noyau + utilisateur) consommé par le processus, en secondes.
pub fn cpu_time_secs() -> Option<f64> {
    let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: pointeurs valides vers des FILETIME locaux.
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u).ok()? };
    Some((filetime_100ns(k) + filetime_100ns(u)) as f64 / 1e7)
}

/// Échantillonneur d'utilisation CPU : pourcentage d'un cœur logique entre deux appels.
pub struct CpuSampler {
    last_cpu: f64,
    last_at: Instant,
    cores: f64,
}

impl CpuSampler {
    pub fn new() -> Self {
        let cores = std::thread::available_parallelism().map(|n| n.get() as f64).unwrap_or(1.0);
        Self { last_cpu: cpu_time_secs().unwrap_or(0.0), last_at: Instant::now(), cores }
    }

    /// Utilisation depuis le dernier appel, en % de la machine entière (0–100).
    pub fn sample(&mut self) -> Option<f64> {
        let now = Instant::now();
        let cpu = cpu_time_secs()?;
        let wall = now.duration_since(self.last_at).as_secs_f64();
        let used = cpu - self.last_cpu;
        self.last_cpu = cpu;
        self.last_at = now;
        (wall > 0.0).then(|| (used / wall / self.cores * 100.0).clamp(0.0, 100.0))
    }
}

impl Default for CpuSampler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_real_process_values() {
        let m = memory().expect("mémoire mesurable");
        assert!(m.working_set > 1 << 20 && m.private_bytes > 0);
        let mut s = CpuSampler::new();
        let t = Instant::now();
        let mut x = 0u64;
        while t.elapsed().as_millis() < 200 {
            x = x.wrapping_add(std::hint::black_box(1));
        }
        assert!(x > 0);
        let pct = s.sample().unwrap();
        assert!(pct > 0.0 && pct <= 100.0, "{pct}");
    }
}
