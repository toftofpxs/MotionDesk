//! Mesures réelles des ressources (aucune valeur estimée) : processus MotionDesk, système, GPU.
//! Une valeur indisponible est renvoyée à `None` et affichée « Non disponible ».

pub mod gpu;

use std::time::Instant;

use serde::Serialize;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes, GetSystemTimes};

use gpu::{GpuSampler, GpuUsage};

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

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemMemory {
    pub total: u64,
    pub used: u64,
}

pub fn system_memory() -> Option<SystemMemory> {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: structure correctement dimensionnée.
    unsafe { GlobalMemoryStatusEx(&mut m).ok()? };
    Some(SystemMemory { total: m.ullTotalPhys, used: m.ullTotalPhys - m.ullAvailPhys })
}

/// (inactif, total) en unités de 100 ns, cumulés sur tous les cœurs.
fn system_times() -> Option<(u64, u64)> {
    let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: pointeurs vers des FILETIME locaux.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()? };
    // Le temps noyau inclut le temps inactif.
    Some((filetime_100ns(idle), filetime_100ns(kernel) + filetime_100ns(user)))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfSample {
    /// CPU utilisé par MotionDesk (% de la machine).
    pub process_cpu: Option<f64>,
    pub process_memory: Option<MemoryUsage>,
    /// CPU total de la machine (%).
    pub system_cpu: Option<f64>,
    pub system_memory: Option<SystemMemory>,
    /// `None` si les compteurs GPU de Windows sont indisponibles.
    pub gpu: Option<GpuUsage>,
    pub cores: usize,
}

/// Échantillonneur conservant les références nécessaires au calcul des taux.
pub struct PerfSampler {
    cpu: CpuSampler,
    sys_last: Option<(u64, u64)>,
    gpu: Option<GpuSampler>,
    gpu_tried: bool,
}

impl PerfSampler {
    pub fn new() -> Self {
        Self { cpu: CpuSampler::new(), sys_last: system_times(), gpu: None, gpu_tried: false }
    }

    pub fn sample(&mut self) -> PerfSample {
        if !self.gpu_tried {
            self.gpu_tried = true;
            self.gpu = GpuSampler::new();
        }
        let system_cpu = system_times().and_then(|(idle, total)| {
            let prev = self.sys_last.replace((idle, total))?;
            let (di, dt) = (idle.saturating_sub(prev.0), total.saturating_sub(prev.1));
            (dt > 0).then(|| ((dt - di.min(dt)) as f64 / dt as f64 * 100.0).clamp(0.0, 100.0))
        });
        PerfSample {
            process_cpu: self.cpu.sample(),
            process_memory: memory(),
            system_cpu,
            system_memory: system_memory(),
            gpu: self.gpu.as_mut().and_then(|g| g.sample(std::process::id())),
            cores: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        }
    }
}

impl Default for PerfSampler {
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

    #[test]
    fn system_metrics_are_real() {
        let m = system_memory().unwrap();
        assert!(m.total > 1 << 30 && m.used > 0 && m.used < m.total);
        let mut p = PerfSampler::new();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let s = p.sample();
        let cpu = s.system_cpu.expect("CPU système");
        assert!((0.0..=100.0).contains(&cpu));
        println!("{s:?}");
    }
}
