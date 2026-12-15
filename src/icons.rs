use egui::{FontData, FontDefinitions, FontFamily};
use std::sync::Arc;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Overview,
    Cpu,
    Memory,
    Disk,
    Network,
    Processes,
    Settings,
    ThisPc,
    Moon,
    Sun,
    Pause,
    Play,
    Search,
    OpenArrow,
    Wifi,
    Ethernet,
    Close,
    ChevronUp,
    ChevronDown,
    ChevronRight,
    ArrowUp,
    ArrowDown,
    SidebarRight,
    Stack,
    Thermometer,
    Gauge,
    Sidebar,
    Power,
    Gpu,
    Activity,
    Apps,
    Bandwidth,
    Cleanup,
    StorageMap,
    Android,
}

impl Icon {
    pub fn glyph(self) -> &'static str {
        use egui_phosphor::bold as p;
        match self {
            Self::Overview => p::SQUARES_FOUR,
            Self::Cpu => p::CPU,
            Self::Memory => p::MEMORY,
            Self::Disk => p::HARD_DRIVE,
            Self::Network => p::GLOBE,
            Self::Processes => p::ARTICLE,
            Self::Settings => p::GEAR_SIX,
            Self::ThisPc => p::DESKTOP,
            Self::Moon => p::MOON,
            Self::Sun => p::SUN,
            Self::Pause => egui_phosphor::fill::PAUSE,
            Self::Play => egui_phosphor::fill::PLAY,
            Self::Search => p::MAGNIFYING_GLASS,
            Self::OpenArrow => p::ARROW_UP_RIGHT,
            Self::Wifi => p::WIFI_HIGH,
            Self::Ethernet => p::PLUGS_CONNECTED,
            Self::Close => p::X,
            Self::ChevronUp => p::CARET_UP,
            Self::ChevronDown => p::CARET_DOWN,
            Self::ChevronRight => p::CARET_RIGHT,
            Self::ArrowUp => p::ARROW_UP,
            Self::ArrowDown => p::ARROW_DOWN,
            Self::SidebarRight => p::SIDEBAR_SIMPLE,
            Self::Stack => p::STACK,
            Self::Thermometer => p::THERMOMETER_SIMPLE,
            Self::Gauge => p::GAUGE,
            Self::Sidebar => p::SIDEBAR_SIMPLE,
            Self::Power => p::LIGHTNING,
            Self::Gpu => p::CUBE_TRANSPARENT,
            Self::Activity => p::CALENDAR_BLANK,
            Self::Apps => p::STACK,
            Self::Bandwidth => p::SPEEDOMETER,
            Self::Cleanup => p::SPARKLE,
            Self::StorageMap => p::HEXAGON,
            Self::Android => p::DEVICE_MOBILE,
        }
    }

    pub fn filled(self) -> bool {
        matches!(self, Self::Pause | Self::Play)
    }
}

pub fn install(fonts: &mut FontDefinitions) {
    fonts.font_data.insert("icons".into(), Arc::new(FontData::from_static(egui_phosphor::Variant::Bold.font_bytes())));
    let mut family = vec!["icons".to_string()];
    if let Some(p) = fonts.families.get(&FontFamily::Proportional) {
        family.extend(p.iter().cloned());
    }
    fonts.families.insert(FontFamily::Name("icons".into()), family);
    fonts.font_data.insert("icons_fill".into(), Arc::new(FontData::from_static(egui_phosphor::Variant::Fill.font_bytes())));
    fonts.families.insert(FontFamily::Name("icons_fill".into()), vec!["icons_fill".to_string()]);
}

pub fn app_icon() -> egui::IconData {
    let img = image::load_from_memory_with_format(include_bytes!("../assets/icon.png"), image::ImageFormat::Png)
        .expect("bundled icon")
        .resize_exact(256, 256, image::imageops::FilterType::Lanczos3)
        .into_rgba8();
    egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
}
