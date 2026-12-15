use crate::data::Frame;
use crate::fmt;
use crate::settings::{BarMeasure, BarStyle, Settings};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, Once, OnceLock};
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub enum TrayAction {
    Show,
    Quit,
}

enum Raw {
    Menu(MenuId),
    Click,
}

pub struct Tray {
    items: Vec<(BarMeasure, TrayIcon)>,
    rx: Receiver<Raw>,
    last_tick: u64,
}

fn menu() -> Option<Menu> {
    let show = MenuItem::with_id("komtrz-show", "Show KomtrZ", true, None);
    let quit = MenuItem::with_id("komtrz-quit", "Quit KomtrZ", true, None);
    let menu = Menu::new();
    menu.append_items(&[&show, &PredefinedMenuItem::separator(), &quit]).ok()?;
    Some(menu)
}

impl Tray {
    pub fn new(ctx: &egui::Context, s: &Settings) -> Option<Self> {
        let mut items = vec![];
        let measures: Vec<BarMeasure> =
            if cfg!(target_os = "macos") { s.menu_bar.clone() } else { s.menu_bar.iter().copied().take(1).collect() };
        for m in measures {
            let first = render(&[0.0; 16], [0x4C, 0xCB, 0x6E]);
            let builder = TrayIconBuilder::new().with_menu(Box::new(menu()?)).with_menu_on_left_click(false).with_tooltip("KomtrZ");
            #[cfg(target_os = "macos")]
            let builder =
                if s.menu_bar_style == BarStyle::Value { builder.with_title(m.short()) } else { builder.with_icon_templated(first) };
            #[cfg(not(target_os = "macos"))]
            let builder = builder.with_icon(first);
            items.push((m, builder.build().ok()?));
        }
        if items.is_empty() {
            return None;
        }
        let (tx, rx) = channel::<Raw>();
        *sink().lock().unwrap() = Some((tx, ctx.clone()));
        static HANDLERS: Once = Once::new();
        HANDLERS.call_once(|| {
            MenuEvent::set_event_handler(Some(std::sync::Arc::new(|e: MenuEvent| forward(Raw::Menu(e.id)))));
            TrayIconEvent::set_event_handler(Some(|e: TrayIconEvent| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                    forward(Raw::Click);
                }
            }));
        });
        Some(Self { items, rx, last_tick: u64::MAX })
    }

    pub fn poll(&self) -> Vec<TrayAction> {
        let mut out = vec![];
        while let Ok(r) = self.rx.try_recv() {
            match r {
                Raw::Click => out.push(TrayAction::Show),
                Raw::Menu(id) if id.as_ref() == "komtrz-show" => out.push(TrayAction::Show),
                Raw::Menu(id) if id.as_ref() == "komtrz-quit" => out.push(TrayAction::Quit),
                Raw::Menu(_) => {}
            }
        }
        out
    }

    pub fn update(&mut self, f: &Frame, accent: [u8; 3], s: &Settings) {
        if f.tick == self.last_tick {
            return;
        }
        self.last_tick = f.tick;
        let tip = format!(
            "KomtrZ\nCPU {}   Memory {}\nDown {}   Up {}",
            fmt::percent(f.s.cpu.total),
            fmt::percent(f.s.mem.load()),
            fmt::net_rate(f.s.net.rx_rate),
            fmt::net_rate(f.s.net.tx_rate)
        );
        for (m, icon) in &self.items {
            let (text, hist, top) = value(*m, f);
            let graph = !cfg!(target_os = "macos") || s.menu_bar_style != BarStyle::Value;
            if graph {
                let vals: Vec<f64> = hist.iter().rev().take(16).rev().copied().collect();
                let top = top.unwrap_or_else(|| vals.iter().copied().fold(0.0001, f64::max));
                let bars: Vec<f32> = vals.iter().map(|v| (v / top) as f32).collect();
                let img = Some(render(&bars, accent));
                #[cfg(target_os = "macos")]
                let _ = icon.set_icon_templated(img);
                #[cfg(not(target_os = "macos"))]
                let _ = icon.set_icon(img);
            }
            #[cfg(target_os = "macos")]
            {
                let title = match s.menu_bar_style {
                    BarStyle::Graph => None,
                    _ if s.menu_bar_names => Some(format!("{} {text}", m.short())),
                    _ => Some(text.clone()),
                };
                icon.set_title(title);
            }
            #[cfg(not(target_os = "macos"))]
            let _ = &text;
            let _ = icon.set_tooltip(Some(&tip));
        }
    }
}

fn value(m: BarMeasure, f: &Frame) -> (String, Vec<f64>, Option<f64>) {
    let sum = |a: Vec<f64>, b: Vec<f64>| a.iter().zip(b.iter()).map(|(x, y)| x + y).collect::<Vec<f64>>();
    match m {
        BarMeasure::Cpu => (fmt::percent(f.s.cpu.total), f.h.cpu.values(), Some(1.0)),
        BarMeasure::Memory => (fmt::percent(f.s.mem.load()), f.h.mem.values(), Some(1.0)),
        BarMeasure::Disk => {
            (f.s.disk.system().map(|v| fmt::compact(v.available)).unwrap_or("-".into()), sum(f.h.read.values(), f.h.write.values()), None)
        }
        BarMeasure::Network => (
            format!("\u{2193}{} \u{2191}{}", fmt::compact(f.s.net.rx_rate), fmt::compact(f.s.net.tx_rate)),
            sum(f.h.rx.values(), f.h.tx.values()),
            None,
        ),
        BarMeasure::Gpu => (fmt::percent(f.s.gpu.device), f.h.gpu.values(), Some(1.0)),
        BarMeasure::Power => (format!("{:.1}W", f.s.power.draw().unwrap_or(0.0)), f.h.power.values(), None),
        BarMeasure::Temperature => ("-".into(), vec![], Some(100.0)),
    }
}

fn render(bars: &[f32], accent: [u8; 3]) -> Icon {
    let (w, h, scale) = if cfg!(target_os = "macos") { (56u32, 36u32, 2.0f32) } else { (32, 32, 32.0 / 18.0) };
    let color = if cfg!(target_os = "macos") { [0, 0, 0] } else { accent };
    let mut px = vec![0u8; (w * h * 4) as usize];
    let graph_w = 26.0 * scale;
    let left = (w as f32 - graph_w) / 2.0;
    let step = graph_w / 16.0;
    let bar_w = (1.2 * scale).max(1.0);
    let n = bars.len().min(16);
    let first = 16 - n;
    for (i, v) in bars.iter().take(16).enumerate() {
        let x0 = left + (first + i) as f32 * step;
        let bh = (v.clamp(0.0, 1.0) * (18.0 - 4.0)).max(1.0) * scale;
        let bottom = h as f32 - 2.0 * scale;
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let cover_x = ((fx + 0.5).min(x0 + bar_w) - (fx - 0.5).max(x0)).clamp(0.0, 1.0);
                if cover_x <= 0.0 || fy > bottom || fy < bottom - bh {
                    continue;
                }
                let k = ((y * w + x) * 4) as usize;
                let a = (cover_x * 255.0) as u8;
                if a > px[k + 3] {
                    px[k..k + 4].copy_from_slice(&[color[0], color[1], color[2], a]);
                }
            }
        }
    }
    Icon::from_rgba(px, w, h).expect("tray icon")
}

type Sink = Mutex<Option<(Sender<Raw>, egui::Context)>>;

fn sink() -> &'static Sink {
    static SINK: OnceLock<Sink> = OnceLock::new();
    SINK.get_or_init(|| Mutex::new(None))
}

fn forward(r: Raw) {
    if let Some((tx, ctx)) = sink().lock().unwrap().as_ref() {
        let _ = tx.send(r);
        ctx.request_repaint();
    }
}
