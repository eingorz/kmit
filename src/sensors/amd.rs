//! AMD metrics from amdgpu's sysfs files.

use std::path::{Path, PathBuf};

use super::{GIB, Sample, drm_devices, hwmon, read_number};

pub struct Amd {
    device: PathBuf,
    hwmon: Option<PathBuf>,
}

impl Amd {
    pub fn detect(root: &Path) -> Vec<Self> {
        drm_devices(root, "0x1002")
            .into_iter()
            .map(|device| Self {
                hwmon: hwmon(&device),
                device,
            })
            .collect()
    }

    pub fn vram_total(&self) -> u64 {
        read_number(self.device.join("mem_info_vram_total")).unwrap_or(0.0) as u64
    }

    pub fn sample(&self, out: &mut Sample) {
        out.gpu_usage = read_number(self.device.join("gpu_busy_percent")).map(|v| v as f32);
        out.vram_gib =
            read_number(self.device.join("mem_info_vram_used")).map(|v| (v / GIB) as f32);
        let Some(hwmon) = &self.hwmon else { return };
        out.gpu_temp = read_number(hwmon.join("temp1_input")).map(|v| (v / 1000.0) as f32);
        // Newer kernels and APUs expose only one of the two.
        out.gpu_power = read_number(hwmon.join("power1_average"))
            .or_else(|| read_number(hwmon.join("power1_input")))
            .map(|uw| (uw / 1e6) as f32);
    }
}
