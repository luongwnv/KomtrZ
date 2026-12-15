pub mod activity;
pub mod android;
pub mod apps;
pub mod bandwidth;
pub mod cleanup;
pub mod cpu;
pub mod disk;
pub mod gpu;
pub mod memory;
pub mod network;
pub mod overview;
pub mod power;
pub mod processes;
pub mod settings;
pub mod storage;
pub mod this_pc;

use crate::app::Page;
use crate::data::{AppGroup, Frame, MachineInfo};
use crate::fmt;
use crate::icons::Icon;
use crate::settings::Settings;
use crate::theme::{self, Measure, Theme, alpha};
use crate::widgets as w;
use egui::{Align, Color32, CursorIcon, Layout, Sense, Ui, vec2};
use std::sync::Arc;

pub use processes::ProcState;

pub enum StickyBit {
    Text(String),
    Tag(String, w::Tone),
    Chip(Icon, String),
}

pub struct Sticky {
    pub values: Vec<(String, String, String)>,
    pub trailing: Vec<StickyBit>,
}

impl Sticky {
    pub fn hero(label: impl Into<String>, main: impl Into<String>, tail: impl Into<String>, trailing: Vec<StickyBit>) -> Self {
        Self { values: vec![(label.into(), main.into(), tail.into())], trailing }
    }
}

pub fn sticky_bar(ui: &mut Ui, t: &Theme, s: &Sticky) {
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 28.0;
        for (label, main, tail) in &s.values {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                w::mono_label(ui, label, t.ink_soft);
                w::big_value(ui, t, main, tail, 26.0);
            });
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for b in s.trailing.iter().rev() {
                match b {
                    StickyBit::Text(x) => {
                        w::text(ui, x, theme::mono(12.0), t.ink_faint);
                    }
                    StickyBit::Tag(x, tone) => {
                        w::tag(ui, t, x, *tone, None);
                    }
                    StickyBit::Chip(i, x) => w::hero_chip_sized(ui, t, Some(*i), x, true),
                }
            }
        });
    });
}

pub struct Ctx<'a> {
    pub t: Theme,
    pub f: Arc<Frame>,
    pub machine: &'a MachineInfo,
    pub settings: &'a mut Settings,
    pub nav: Option<Page>,
    pub procs: &'a mut ProcState,
    pub toast: Option<(String, bool)>,
    pub source: &'static str,
    pub sticky: Option<Sticky>,
}

impl Ctx<'_> {
    pub fn axis(&self) -> Vec<String> {
        fmt::time_axis(self.f.h.cpu.capacity() as f64 * self.settings.interval)
    }

    pub fn show_process(&mut self, pid: u32) {
        self.procs.selected = Some(pid);
        self.procs.query.clear();
        self.nav = Some(Page::Processes);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn hero(ui: &mut Ui, t: &Theme, label: &str, main: &str, tail: &str, size: f32, caption: Option<&str>, mut right: impl FnMut(&mut Ui)) {
    ui.horizontal_top(|ui| {
        let left = ui
            .vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                w::mono_label(ui, label, t.ink_soft);
                w::big_value(ui, t, main, tail, size);
                if let Some(c) = caption {
                    w::text(ui, c, theme::mono(12.0), t.ink_faint);
                }
            })
            .response
            .rect;
        let avail = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width(), left.height()));
        let mut probe = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(avail)
                .layout(Layout::right_to_left(Align::Min))
                .sizing_pass()
                .invisible()
                .id_salt("hero-probe"),
        );
        right(&mut probe);
        let need = probe.min_rect().size();
        let (slot, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), left.height().max(need.y)), egui::Sense::hover());
        let r = egui::Rect::from_min_max(egui::pos2(slot.right() - need.x, slot.bottom() - need.y), slot.max);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(Layout::right_to_left(Align::Max)).id_salt("hero-right"));
        right(&mut child);
    });
}

pub fn stat_block(ui: &mut Ui, t: &Theme, label: &str, value: &str, color: Color32) {
    let lg = ui.painter().layout_no_wrap(label.to_string(), theme::body(12.0), t.ink_soft);
    let vg = ui.painter().layout_no_wrap(value.to_string(), theme::body(22.0), t.ink);
    let inner = (lg.size().x + 8.0).max(vg.size().x);
    let (r, _) = ui.allocate_exact_size(vec2(16.0 + 1.0 + 14.0 + inner, 52.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(egui::Rect::from_min_size(egui::pos2(r.left() + 16.0, r.top()), vec2(1.0, r.height())), 0.0, t.line);
    let x = r.left() + 31.0;
    p.rect_filled(egui::Rect::from_min_size(egui::pos2(x, r.top() + 2.0), vec2(2.0, 12.0)), 0.0, color);
    p.galley(egui::pos2(x + 8.0, r.top() + 8.0 - lg.size().y / 2.0), lg, t.ink_soft);
    p.galley(egui::pos2(x, r.top() + 20.0), vg, t.ink);
}

#[derive(Clone, Copy)]
pub enum TopMetric {
    Cpu,
    Memory,
}

pub fn top_apps(ui: &mut Ui, c: &mut Ctx, title: &str, metric: TopMetric, limit: usize, fill: bool) {
    let t = c.t;
    let value = |g: &AppGroup| match metric {
        TopMetric::Cpu => g.cpu,
        TopMetric::Memory => g.memory,
    };
    let label = |g: &AppGroup| match metric {
        TopMetric::Cpu => fmt::percent1(g.cpu),
        TopMetric::Memory => fmt::bytes(g.memory),
    };
    let tint = match metric {
        TopMetric::Cpu => t.accent_tint(Measure::Cpu),
        TopMetric::Memory => t.tint(Measure::Memory),
    };
    let mut groups: Vec<&AppGroup> = c.f.groups.iter().filter(|g| value(g) > 0.0).collect();
    groups.sort_by(|a, b| value(b).total_cmp(&value(a)));
    groups.truncate(limit);
    let top = groups.first().map(|g| value(g)).unwrap_or(1.0).max(1e-4);
    let open = std::cell::Cell::new(None);
    w::card_with(
        ui,
        &t,
        title,
        None,
        fill,
        |ui| {
            if w::square_button(ui, &t, Icon::Processes, 30.0, false, false, "Show processes").clicked() {
                open.set(Some(0));
            }
        },
        |ui| {
            if groups.is_empty() {
                w::empty_state(ui, &t, Icon::Processes, "Nothing right now", "No app is busy here at the moment.");
                return;
            }
            ui.spacing_mut().item_spacing.y = 2.0;
            for g in &groups {
                let width = ui.available_width();
                let (rect, resp) = ui.allocate_exact_size(vec2(width, 38.0), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(rect.expand2(vec2(6.0, 0.0)), 8.0, alpha(t.ink_ghost, 0.3));
                }
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
                w::avatar(&mut child, &t, &g.name, &g.exe, 22.0);
                child.add_space(4.0);
                child.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.horizontal(|ui| {
                        w::text(ui, &g.name, theme::body(13.0), t.ink);
                        if g.count > 1 {
                            w::text(ui, g.count.to_string(), theme::mono(11.0), t.ink_faint);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            w::text(ui, label(g), theme::mono(12.0), t.ink);
                        });
                    });
                    w::capsule_bar(ui, &t, value(g) / top, tint, 4.0);
                });
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    open.set(Some(g.top_pid));
                }
            }
        },
    );
    match open.get() {
        Some(0) => c.nav = Some(Page::Processes),
        Some(pid) => c.show_process(pid),
        None => {}
    }
}

pub fn temperature_panel(ui: &mut Ui, t: &crate::theme::Theme, sensors: &crate::data::SensorSnap, limit: usize) {
    use crate::data::Thermal;
    let mac = cfg!(target_os = "macos");
    let linux = cfg!(target_os = "linux");
    let sub = if sensors.readings.is_empty() && linux {
        "No readable sensors".to_string()
    } else if sensors.readings.is_empty() && !mac {
        "Not exposed by Windows without a driver".to_string()
    } else {
        format!("Hottest {}", sensors.cpu_temp.map(|c| format!("{c:.0}°")).unwrap_or("--".into()))
    };
    let thermal = sensors.thermal;
    w::card_with(
        ui,
        t,
        "Temperatures",
        Some(&sub),
        true,
        |ui| {
            if let Some(th) = thermal {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    w::tag(ui, t, th.title(), if th == Thermal::Nominal { w::Tone::Good } else { w::Tone::Warn }, None);
                });
            }
        },
        |ui| {
            if sensors.readings.is_empty() {
                if mac {
                    w::empty_state(ui, t, crate::icons::Icon::Thermometer, "Measuring", "Reading the sensors of this Mac.");
                } else if linux {
                    w::text(
                        ui,
                        "No hwmon or thermal zone sensors are readable here. Installing lm-sensors and running sensors-detect can load the drivers.",
                        crate::theme::body(12.0),
                        t.ink_faint,
                    );
                } else {
                    w::text(
                        ui,
                        "Windows has no public user-mode API for CPU temperature. A later phase reads sensors through an optional LibreHardwareMonitor bridge.",
                        crate::theme::body(12.0),
                        t.ink_faint,
                    );
                }
                return;
            }
            let mut hot: Vec<_> = sensors.readings.iter().collect();
            hot.sort_by(|a, b| b.celsius.total_cmp(&a.celsius));
            ui.spacing_mut().item_spacing.y = 7.0;
            for s in hot.into_iter().take(limit) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let (r, _) = ui.allocate_exact_size(egui::vec2(150.0, 14.0), egui::Sense::hover());
                    ui.painter().with_clip_rect(r).text(
                        r.left_center(),
                        egui::Align2::LEFT_CENTER,
                        &s.name,
                        crate::theme::body(12.0),
                        t.ink_soft,
                    );
                    let color = if s.celsius > 85.0 {
                        t.danger
                    } else if !t.colorful {
                        t.primary
                    } else if s.celsius > 65.0 {
                        t.warn
                    } else {
                        crate::theme::alpha(crate::theme::hex(0xEF4B4B), 0.8)
                    };
                    let meter_w = (ui.available_width() - 46.0).max(40.0);
                    ui.allocate_ui(egui::vec2(meter_w, 14.0), |ui| {
                        ui.set_width(meter_w);
                        w::tick_meter(ui, t, s.celsius / 110.0, 30, color, 12.0);
                    });
                    let (r, _) = ui.allocate_exact_size(egui::vec2(36.0, 14.0), egui::Sense::hover());
                    ui.painter().text(
                        r.right_center(),
                        egui::Align2::RIGHT_CENTER,
                        format!("{:.0}°", s.celsius),
                        crate::theme::mono(12.0),
                        t.ink,
                    );
                });
            }
        },
    );
}
