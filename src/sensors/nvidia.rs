//! NVIDIA metrics through NVML, loaded at run time.

use std::rc::Rc;

use nvml_wrapper::{Nvml, enum_wrappers::device::TemperatureSensor};

use super::{GIB, Sample};

pub struct Nvidia {
    nvml: Rc<Nvml>,
    index: u32,
}

impl Nvidia {
    /// Empty without the NVIDIA driver.
    pub fn detect() -> Vec<Self> {
        let Ok(nvml) = Nvml::init() else {
            return Vec::new();
        };
        let count = nvml.device_count().unwrap_or(0);
        let nvml = Rc::new(nvml);
        (0..count)
            .map(|index| Self {
                nvml: nvml.clone(),
                index,
            })
            .collect()
    }

    pub fn name(&self) -> String {
        self.nvml
            .device_by_index(self.index)
            .and_then(|d| d.name())
            .unwrap_or_else(|_| "NVIDIA GPU".into())
    }

    pub fn sample(&self, out: &mut Sample) {
        let Ok(device) = self.nvml.device_by_index(self.index) else {
            return;
        };
        out.gpu_usage = device.utilization_rates().ok().map(|u| u.gpu as f32);
        out.gpu_temp = device
            .temperature(TemperatureSensor::Gpu)
            .ok()
            .map(|t| t as f32);
        out.gpu_power = device.power_usage().ok().map(|mw| mw as f32 / 1000.0);
        out.vram_gib = device
            .memory_info()
            .ok()
            .map(|m| (m.used as f64 / GIB) as f32);
    }
}
