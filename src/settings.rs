use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Appearance {
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Hash)]
pub enum BarMeasure {
    Cpu,
    Memory,
    Disk,
    Network,
    Gpu,
    Power,
    Temperature,
}

impl BarMeasure {
    pub const ALL: [BarMeasure; 7] = [Self::Cpu, Self::Memory, Self::Disk, Self::Network, Self::Gpu, Self::Power, Self::Temperature];

    pub fn title(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Memory => "Memory",
            Self::Disk => "Disk",
            Self::Network => "Network",
            Self::Gpu => "GPU",
            Self::Power => "Power",
            Self::Temperature => "Temperature",
        }
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn short(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Memory => "MEM",
            Self::Disk => "DISK",
            Self::Network => "NET",
            Self::Gpu => "GPU",
            Self::Power => "PWR",
            Self::Temperature => "TEMP",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum BarStyle {
    Value,
    Graph,
    Both,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Settings {
    pub appearance: Appearance,
    pub accent: u32,
    pub colorful: bool,
    pub interval: f64,
    pub close_to_tray: bool,
    pub tray_icon: bool,
    pub sidebar: bool,
    pub machine_photo_online: bool,
    pub primary: u32,
    pub net_bits: bool,
    pub open_at_login: bool,
    pub menu_bar: Vec<BarMeasure>,
    pub menu_bar_names: bool,
    pub menu_bar_style: BarStyle,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            appearance: Appearance::System,
            accent: 0x4CCB6E,
            colorful: false,
            interval: 1.0,
            close_to_tray: cfg!(windows),
            tray_icon: true,
            sidebar: true,
            machine_photo_online: false,
            primary: 0,
            net_bits: false,
            open_at_login: false,
            menu_bar: vec![BarMeasure::Cpu],
            menu_bar_names: false,
            menu_bar_style: if cfg!(target_os = "macos") { BarStyle::Value } else { BarStyle::Graph },
        }
    }
}

fn path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("KomtrZ").join("settings.json"))
}

impl Settings {
    pub fn load() -> Self {
        path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(p) = path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(tmp, p);
            }
        }
    }
}
