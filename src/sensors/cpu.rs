//! Whole-system CPU load, CPU temperature and used memory.

use std::path::{Path, PathBuf};

use super::{Sample, read_number};

/// hwmon drivers that report the CPU package temperature.
const CPU_HWMON: [&str; 3] = ["k10temp", "zenpower", "coretemp"];

pub struct Cpu {
    stat: PathBuf,
    meminfo: PathBuf,
    temp: Option<PathBuf>,
    /// (busy, total) jiffies at the previous sample.
    last: Option<(u64, u64)>,
    usage: Option<f32>,
}

impl Cpu {
    pub fn new(root: &Path) -> Self {
        let temp = std::fs::read_dir(root.join("sys/class/hwmon"))
            .into_iter()
            .flatten()
            .filter_map(|e| Some(e.ok()?.path()))
            .find(|dir| {
                std::fs::read_to_string(dir.join("name"))
                    .is_ok_and(|n| CPU_HWMON.contains(&n.trim()))
            })
            .map(|dir| dir.join("temp1_input"));
        Self {
            stat: root.join("proc/stat"),
            meminfo: root.join("proc/meminfo"),
            temp,
            last: None,
            usage: None,
        }
    }

    pub fn sample(&mut self, out: &mut Sample) {
        if let Some(now) = std::fs::read_to_string(&self.stat)
            .ok()
            .and_then(|s| busy_total(&s))
            && let Some((busy, total)) = self.last.replace(now)
        {
            // Two samples within one clock tick keep the previous value.
            if now.1 > total {
                self.usage = Some(100.0 * (now.0 - busy) as f32 / (now.1 - total) as f32);
            }
        }
        out.cpu_usage = self.usage;
        out.cpu_temp = self
            .temp
            .clone()
            .and_then(read_number)
            .map(|v| (v / 1000.0) as f32);
        out.ram_gib = std::fs::read_to_string(&self.meminfo)
            .ok()
            .and_then(|text| {
                let kib = |key: &str| -> Option<u64> {
                    let line = text.lines().find(|l| l.starts_with(key))?;
                    line.split_whitespace().nth(1)?.parse().ok()
                };
                let used = kib("MemTotal:")?.saturating_sub(kib("MemAvailable:")?);
                Some(used as f32 / (1 << 20) as f32)
            });
    }
}

fn busy_total(stat: &str) -> Option<(u64, u64)> {
    // user nice system idle iowait irq softirq steal
    let fields: Vec<u64> = stat
        .lines()
        .next()?
        .split_whitespace()
        .skip(1)
        .take(8)
        .map(|f| f.parse().ok())
        .collect::<Option<_>>()?;
    let total = fields.iter().sum::<u64>();
    Some((total - fields.get(3)? - fields.get(4)?, total))
}
