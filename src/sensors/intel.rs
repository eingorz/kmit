//! Intel metrics from the i915 / xe hwmon files. Written from kernel
//! documentation and never run on Intel hardware. Utilisation needs perf
//! access, so it is not reported.

use std::path::{Path, PathBuf};
use std::time::Instant;

use super::{drm_devices, hwmon, read_number, Sample};

pub struct Intel {
    hwmon: Option<PathBuf>,
    /// Last energy counter in microjoules, to derive power.
    energy: Option<(Instant, f64)>,
}

impl Intel {
    pub fn detect(root: &Path) -> Vec<Self> {
        drm_devices(root, "0x8086")
            .into_iter()
            .map(|device| Self {
                hwmon: hwmon(&device),
                energy: None,
            })
            .collect()
    }

    pub fn sample(&mut self, out: &mut Sample) {
        let Some(hwmon) = &self.hwmon else { return };
        out.gpu_temp = read_number(hwmon.join("temp1_input")).map(|v| (v / 1000.0) as f32);
        if let Some(energy) = read_number(hwmon.join("energy1_input")) {
            let now = Instant::now();
            if let Some((then, last)) = self.energy.replace((now, energy)) {
                let seconds = now.duration_since(then).as_secs_f64();
                if seconds > 0.0 && energy >= last {
                    out.gpu_power = Some(((energy - last) / 1e6 / seconds) as f32);
                }
            }
        }
    }
}
