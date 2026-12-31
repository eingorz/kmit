//! System metrics. Anything that cannot be read stays `None` and is hidden.

mod amd;
mod cpu;
mod intel;
mod nvidia;

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sample {
    /// Percent.
    pub gpu_usage: Option<f32>,
    /// Degrees Celsius.
    pub gpu_temp: Option<f32>,
    /// Watts.
    pub gpu_power: Option<f32>,
    /// GiB.
    pub vram_gib: Option<f32>,
    pub cpu_usage: Option<f32>,
    pub cpu_temp: Option<f32>,
    pub ram_gib: Option<f32>,
}

enum Gpu {
    Nvidia(nvidia::Nvidia),
    Amd(amd::Amd),
    Intel(intel::Intel),
}

pub struct Sensors {
    gpus: Vec<Gpu>,
    cpu: cpu::Cpu,
}

impl Sensors {
    pub fn new() -> Self {
        let mut sensors = Self::with_root(Path::new("/"));
        let nvidia = nvidia::Nvidia::detect().into_iter().map(Gpu::Nvidia);
        sensors.gpus.splice(0..0, nvidia);
        sensors
    }

    /// Only the sysfs and procfs sources, under `root`.
    fn with_root(root: &Path) -> Self {
        let mut amd = amd::Amd::detect(root);
        // The discrete card is the one with the most memory.
        amd.sort_by_key(|g| std::cmp::Reverse(g.vram_total()));
        let gpus = amd
            .into_iter()
            .map(Gpu::Amd)
            .chain(intel::Intel::detect(root).into_iter().map(Gpu::Intel))
            .collect();
        Self {
            gpus,
            cpu: cpu::Cpu::new(root),
        }
    }

    /// Names in the order `sample` numbers the cards.
    pub fn gpu_names(&self) -> Vec<String> {
        self.gpus
            .iter()
            .map(|gpu| match gpu {
                Gpu::Nvidia(g) => g.name(),
                Gpu::Amd(_) => "AMD GPU".into(),
                Gpu::Intel(_) => "Intel GPU".into(),
            })
            .collect()
    }

    pub fn sample(&mut self, gpu: usize) -> Sample {
        let mut sample = Sample::default();
        match self.gpus.get_mut(gpu) {
            Some(Gpu::Nvidia(g)) => g.sample(&mut sample),
            Some(Gpu::Amd(g)) => g.sample(&mut sample),
            Some(Gpu::Intel(g)) => g.sample(&mut sample),
            None => {}
        }
        self.cpu.sample(&mut sample);
        sample
    }
}

fn read_number(path: PathBuf) -> Option<f64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// PCI graphics cards of one vendor, as their sysfs `device` directories.
fn drm_devices(root: &Path, vendor: &str) -> Vec<PathBuf> {
    let mut cards: Vec<PathBuf> = std::fs::read_dir(root.join("sys/class/drm"))
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            let index = name.strip_prefix("card")?;
            index.parse::<u32>().ok()?;
            let device = entry.path().join("device");
            let id = std::fs::read_to_string(device.join("vendor")).ok()?;
            (id.trim() == vendor).then_some(device)
        })
        .collect();
    cards.sort();
    cards
}

/// The first `hwmon*` directory below `dir`.
fn hwmon(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir.join("hwmon"))
        .ok()?
        .filter_map(|e| Some(e.ok()?.path()))
        .min()
}

const GIB: f64 = (1u64 << 30) as f64;

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("kmit-test-{name}-{}", std::process::id()));
        for (path, content) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        root
    }

    #[test]
    fn missing_sensors_read_as_none() {
        let root = tree("empty", &[("unused", "")]);
        assert_eq!(Sensors::with_root(&root).sample(0), Sample::default());
    }

    #[test]
    fn amd_cpu_and_memory() {
        let d = "sys/class/drm/card0/device";
        let root = tree(
            "amd",
            &[
                (&format!("{d}/vendor"), "0x1002\n"),
                (&format!("{d}/gpu_busy_percent"), "42\n"),
                (&format!("{d}/mem_info_vram_used"), "2147483648\n"),
                (&format!("{d}/hwmon/hwmon6/temp1_input"), "51000\n"),
                (&format!("{d}/hwmon/hwmon6/power1_average"), "30000000\n"),
                ("sys/class/hwmon/hwmon2/name", "k10temp\n"),
                ("sys/class/hwmon/hwmon2/temp1_input", "58000\n"),
                ("proc/stat", "cpu  100 0 100 800 0 0 0 0 0 0\n"),
                (
                    "proc/meminfo",
                    "MemTotal: 33554432 kB\nMemAvailable: 16777216 kB\n",
                ),
            ],
        );
        let mut sensors = Sensors::with_root(&root);
        let first = sensors.sample(0);
        assert_eq!(first.cpu_usage, None, "usage needs two samples");
        std::fs::write(root.join("proc/stat"), "cpu  150 0 150 900 0 0 0 0 0 0\n").unwrap();
        let s = sensors.sample(0);
        assert_eq!(s.gpu_usage, Some(42.0));
        assert_eq!(s.gpu_temp, Some(51.0));
        assert_eq!(s.gpu_power, Some(30.0));
        assert_eq!(s.vram_gib, Some(2.0));
        assert_eq!(s.cpu_usage, Some(50.0));
        assert_eq!(s.cpu_temp, Some(58.0));
        assert_eq!(s.ram_gib, Some(16.0));
    }

    #[test]
    fn intel_reports_what_sysfs_has() {
        let d = "sys/class/drm/card0/device";
        let root = tree(
            "intel",
            &[
                (&format!("{d}/vendor"), "0x8086\n"),
                (&format!("{d}/hwmon/hwmon3/temp1_input"), "47000\n"),
            ],
        );
        let s = Sensors::with_root(&root).sample(0);
        assert_eq!(s.gpu_temp, Some(47.0));
        assert_eq!(s.gpu_usage, None);
    }
}
