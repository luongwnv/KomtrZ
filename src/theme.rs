use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId};
use std::sync::Arc;

pub const RADIUS: u8 = 18;

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub colorful: bool,
    pub canvas: Color32,
    pub sidebar: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub well: Color32,
    pub pill_on: Color32,
    pub line: Color32,
    pub line_soft: Color32,
    pub ink: Color32,
    pub ink_soft: Color32,
    pub ink_faint: Color32,
    pub ink_ghost: Color32,
    pub inverse: Color32,
    pub selected: Color32,
    pub accent: Color32,
    pub accent_deep: Color32,
    pub primary: Color32,
    pub warn: Color32,
    pub danger: Color32,
}

pub const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub fn alpha(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a.clamp(0.0, 1.0))
}

impl Theme {
    pub fn with_primary(mut self, primary: u32) -> Self {
        if primary != 0 {
            self.primary = hex(primary);
        }
        self
    }

    pub fn new(dark: bool, accent: u32, colorful: bool) -> Self {
        let p = |l: u32, d: u32| hex(if dark { d } else { l });
        let a = hex(accent);
        let ink = p(0x0B0B0D, 0xF3F3F4);
        Self {
            dark,
            colorful,
            canvas: p(0xEDEDEF, 0x0C0C0E),
            sidebar: p(0xE6E6E9, 0x111114),
            panel: p(0xF6F6F7, 0x161619),
            raised: p(0xFFFFFF, 0x1E1E22),
            well: p(0xE9E9EC, 0x0E0E10),
            pill_on: p(0xFFFFFF, 0x38383F),
            line: p(0xDEDEE2, 0x26262B),
            line_soft: p(0xE8E8EB, 0x1F1F23),
            ink,
            ink_soft: p(0x5E5E64, 0xA3A3A9),
            ink_faint: p(0x9B9BA1, 0x67676E),
            ink_ghost: p(0xCFCFD4, 0x34343A),
            inverse: p(0xFFFFFF, 0x0B0B0D),
            selected: ink,
            accent: a,
            accent_deep: Color32::from_rgb((a.r() as f32 * 0.7) as u8, (a.g() as f32 * 0.7) as u8, (a.b() as f32 * 0.7) as u8),
            primary: ink,
            warn: hex(0xF2A33A),
            danger: hex(0xEF4B4B),
        }
    }

    pub fn tint(&self, m: Measure) -> Color32 {
        if self.colorful { m.hue(self) } else { self.primary }
    }

    pub fn accent_tint(&self, m: Measure) -> Color32 {
        if self.colorful { m.hue(self) } else { self.accent }
    }

    pub fn visuals(&self) -> egui::Visuals {
        let mut v = if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = self.canvas;
        v.window_fill = self.raised;
        v.extreme_bg_color = self.well;
        v.faint_bg_color = self.panel;
        v.override_text_color = Some(self.ink);
        v.selection.bg_fill = alpha(self.accent, 0.35);
        v.selection.stroke.color = self.ink;
        v.hyperlink_color = self.accent_deep;
        v.window_corner_radius = egui::CornerRadius::same(14);
        v.window_stroke = egui::Stroke::new(1.0, self.line);
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, self.line_soft);
        v.widgets.inactive.bg_fill = self.raised;
        v.widgets.inactive.weak_bg_fill = self.raised;
        v.widgets.hovered.weak_bg_fill = self.well;
        v.widgets.active.weak_bg_fill = self.well;
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = egui::CornerRadius::same(8);
        }
        v
    }
}

pub const PRIMARIES: [(&str, u32); 8] = [
    ("Slate", 0x4A5568),
    ("Navy", 0x1F3A68),
    ("Blue", 0x2F6FD6),
    ("Plum", 0x6B3FA0),
    ("Wine", 0x8C2F4B),
    ("Brown", 0x7A4B2A),
    ("Forest", 0x2E6B45),
    ("Teal", 0x1F7A72),
];

pub const ACCENTS: [(&str, u32); 10] = [
    ("Green", 0x4CCB6E),
    ("Blue", 0x3E8BF0),
    ("Indigo", 0x5E5CE6),
    ("Purple", 0x8E6CF2),
    ("Pink", 0xE66AA6),
    ("Red", 0xEF4B4B),
    ("Orange", 0xF0873E),
    ("Yellow", 0xEDB93A),
    ("Teal", 0x2FB5A5),
    ("Graphite", 0x8A8A90),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Measure {
    Cpu,
    Memory,
    Disk,
    Network,
    Gpu,
    Power,
}

impl Measure {
    pub fn hue(self, t: &Theme) -> Color32 {
        match self {
            Self::Cpu => t.accent,
            Self::Memory => hex(0x3E8BF0),
            Self::Disk => hex(0xF0873E),
            Self::Network => hex(0xE66AA6),
            Self::Gpu => hex(0x8E6CF2),
            Self::Power => hex(0xEDB93A),
        }
    }
}

const WEIGHTS: [(&str, f32); 4] = [("light", 300.0), ("regular", 400.0), ("medium", 510.0), ("semibold", 590.0)];
const OPSZ: [f32; 8] = [17.0, 20.0, 24.0, 28.0, 36.0, 48.0, 64.0, 96.0];

fn optical(weight: &str, size: f32) -> FontId {
    let o = OPSZ.iter().rev().find(|o| **o <= size).copied().unwrap_or(OPSZ[0]);
    FontId::new(size, FontFamily::Name(format!("{weight}-{o}").into()))
}

pub fn light(size: f32) -> FontId {
    optical("light", size)
}

pub fn body(size: f32) -> FontId {
    optical("regular", size)
}

pub fn medium(size: f32) -> FontId {
    optical("medium", size)
}

pub fn semibold(size: f32) -> FontId {
    optical("semibold", size)
}

pub fn mono(size: f32) -> FontId {
    optical("regular", size)
}

pub fn icon(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

pub fn icon_fill(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons_fill".into()))
}

fn read(paths: &[&str]) -> Option<(String, Vec<u8>)> {
    paths.iter().find_map(|p| std::fs::read(p).ok().map(|b| (p.to_string(), b)))
}

fn variable(bytes: &'static [u8], weight: f32, opsz: f32) -> FontData {
    let mut d = FontData::from_static(bytes);
    d.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", weight), (b"opsz", opsz)]);
    d
}

#[cfg(windows)]
const UI_FONTS: &[&str] = &[r"C:\Windows\Fonts\SegUIVar.ttf"];
#[cfg(target_os = "macos")]
const UI_FONTS: &[&str] = &["/System/Library/Fonts/SFNS.ttf"];

#[cfg(windows)]
const STATIC_FONTS: &[[&str; 3]] = &[[r"C:\Windows\Fonts\segoeuil.ttf", r"C:\Windows\Fonts\segoeui.ttf", r"C:\Windows\Fonts\seguisb.ttf"]];
#[cfg(target_os = "macos")]
const STATIC_FONTS: &[[&str; 3]] = &[];
#[cfg(not(any(windows, target_os = "macos")))]
const STATIC_FONTS: &[[&str; 3]] = &[];

#[cfg(windows)]
const MONO_FONTS: &[&str] = &[r"C:\Windows\Fonts\CascadiaMono.ttf", r"C:\Windows\Fonts\consola.ttf"];
#[cfg(target_os = "macos")]
const MONO_FONTS: &[&str] = &["/System/Library/Fonts/SFNSMono.ttf", "/System/Library/Fonts/Menlo.ttc"];
#[cfg(not(any(windows, target_os = "macos")))]
const MONO_FONTS: &[&str] = &[
    "/usr/share/fonts/truetype/ubuntu/UbuntuMono[wght].ttf",
    "/usr/share/fonts/truetype/ubuntu/UbuntuMono-R.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
];

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let fallback_prop = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let fallback_mono = fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();

    let mut statics: [Vec<String>; 4] = Default::default();
    #[cfg(target_os = "linux")]
    let ui_font: Option<&'static [u8]> = Some(include_bytes!("../assets/fonts/InterVariable.ttf"));
    #[cfg(not(target_os = "linux"))]
    let ui_font: Option<&'static [u8]> = read(UI_FONTS).map(|(_, b)| &*Box::leak(b.into_boxed_slice()));
    let set = STATIC_FONTS.iter().find(|s| std::path::Path::new(s[1]).exists());
    if ui_font.is_none()
        && let Some(set) = set
    {
        for (i, path) in set.iter().enumerate() {
            if let Ok(b) = std::fs::read(path) {
                let key = format!("ui-static-{i}");
                fonts.font_data.insert(key.clone(), Arc::new(FontData::from_owned(b)));
                match i {
                    0 => statics[0].push(key),
                    1 => statics[1].push(key),
                    _ => {
                        statics[2].push(key.clone());
                        statics[3].push(key);
                    }
                }
            }
        }
    }
    for (i, (name, w)) in WEIGHTS.iter().enumerate() {
        for o in OPSZ {
            let mut list = match ui_font {
                Some(bytes) => {
                    let key = format!("ui-{w}-{o}");
                    fonts.font_data.insert(key.clone(), Arc::new(variable(bytes, *w, o)));
                    vec![key]
                }
                None if !statics[i].is_empty() => statics[i].clone(),
                None => statics[1].clone(),
            };
            list.extend(fallback_prop.iter().cloned());
            if *name == "regular" && o == OPSZ[0] {
                fonts.families.insert(FontFamily::Proportional, list.clone());
            }
            fonts.families.insert(FontFamily::Name(format!("{name}-{o}").into()), list);
        }
    }

    let mut mono = vec![];
    if let Some((_, b)) = read(MONO_FONTS) {
        fonts.font_data.insert("mono".into(), Arc::new(FontData::from_owned(b)));
        mono.push("mono".to_string());
    }
    mono.extend(fallback_mono);
    fonts.families.insert(FontFamily::Monospace, mono);

    crate::icons::install(&mut fonts);
    ctx.set_fonts(fonts);
}
