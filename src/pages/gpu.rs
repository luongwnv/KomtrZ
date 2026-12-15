use super::{Ctx, hero};
use crate::fmt;
use crate::icons::Icon;
use crate::theme::{self, Measure, Theme};
use crate::widgets::{self as w, Tone};
use egui::{Sense, Ui, vec2};

pub fn show(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let f = c.f.clone();
    let g = &f.s.gpu;
    let tint = t.tint(Measure::Gpu);
    if !g.available {
        w::card(ui, &t, "Graphics", None, false, |ui| {
            w::empty_state(ui, &t, Icon::Gpu, "No GPU to Show", "This computer reports no graphics processor's use.");
        });
        return;
    }
    let caption = match g.cores {
        _ if g.vram > 0.0 => format!("{} / {} dedicated memory", g.name, fmt::bytes(g.vram)),
        Some(n) => format!("{} / {n} GPU cores", g.name),
        None => g.name.clone(),
    };
    c.sticky = Some(super::Sticky::hero(
        "Graphics in use",
        format!("{}", (g.device * 100.0) as i32),
        "%",
        vec![super::StickyBit::Text(format!("3D {}", fmt::percent(g.three_d)))],
    ));
    hero(ui, &t, "Graphics in use", &format!("{}", (g.device * 100.0) as i32), "%", 72.0, Some(&caption), |ui| {
        let (r, _) = ui.allocate_exact_size(vec2(130.0, 130.0), Sense::hover());
        w::tick_ring(ui.painter(), &t, r, g.device, tint, 72);
        let p = ui.painter();
        p.text(r.center() - vec2(0.0, 7.0), egui::Align2::CENTER_CENTER, fmt::percent(g.three_d), theme::body(20.0), t.ink);
        p.text(r.center() + vec2(0.0, 14.0), egui::Align2::CENTER_CENTER, "3D", theme::mono(11.0), t.ink_faint);
    });

    w::card(ui, &t, "Utilization over time", None, false, |ui| {
        w::bar_history(ui, &t, &f.h.gpu.padded(), Some(1.0), tint, 3.0, 180.0, &fmt::percent);
    });

    w::row(ui, 230.0, &[1.0, 1.0], |i, ui| match i {
        0 => {
            w::card(ui, &t, "Engines", None, true, |ui| {
                ui.spacing_mut().item_spacing.y = 14.0;
                engine(ui, &t, "Device", g.device, tint);
                if let Some(tiler) = g.tiler {
                    engine(ui, &t, "Renderer", g.three_d, tint);
                    engine(ui, &t, "Tiler", tiler, tint);
                    return;
                }
                engine(ui, &t, "3D", g.three_d, tint);
                engine(ui, &t, "Copy", g.copy, tint);
                engine(ui, &t, "Video", g.video_decode.max(g.video_encode), tint);
                engine(ui, &t, "Compute", g.compute, tint);
            });
        }
        _ => {
            w::card(ui, &t, "Memory and power", None, true, |ui| {
                ui.columns(2, |cols| {
                    let (v, u) = fmt::bytes_parts(g.dedicated_used);
                    w::stat_cell(&mut cols[0], &t, "Dedicated memory", &v, &u, 22.0);
                    let (v, u) = fmt::bytes_parts(g.shared_used);
                    w::stat_cell(&mut cols[1], &t, "Shared memory", &v, &u, 22.0);
                });
                if g.vram > 0.0 {
                    w::tick_meter(ui, &t, g.dedicated_used / g.vram, 40, tint, 14.0);
                }
                let note = if g.vram > 0.0 {
                    format!("{} of dedicated video memory. Shared memory is system RAM the GPU borrows.", fmt::bytes(g.vram))
                } else {
                    "This GPU shares system memory with the processor.".to_string()
                };
                ui.add(egui::Label::new(egui::RichText::new(note).font(theme::body(12.0)).color(t.ink_faint)).wrap());
            });
        }
    });

    let displays = &c.machine.displays;
    if !displays.is_empty() {
        let sub = format!("{} connected", displays.len());
        w::card(ui, &t, "Displays", Some(&sub), false, |ui| {
            let n = displays.len();
            ui.columns(n, |cols| {
                for (d, col) in displays.iter().zip(cols.iter_mut()) {
                    egui::Frame::new().fill(t.raised).corner_radius(12.0).inner_margin(egui::Margin::same(14)).show(col, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 8.0;
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                            w::icon_glyph(ui.painter(), r.center(), Icon::ThisPc, 14.0, t.ink);
                            w::text(ui, &d.name, theme::medium(13.0), t.ink);
                            if d.main {
                                w::tag(ui, &t, "MAIN", Tone::Dark, None);
                            }
                        });
                        w::text(ui, &d.resolution, theme::mono(12.0), t.ink_soft);
                        if !d.refresh.is_empty() {
                            w::text(ui, &d.refresh, theme::mono(11.0), t.ink_faint);
                        }
                    });
                }
            });
        });
    }
}

fn engine(ui: &mut Ui, t: &Theme, name: &str, v: f64, tint: egui::Color32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let (r, _) = ui.allocate_exact_size(vec2(70.0, 16.0), Sense::hover());
        ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, name, theme::body(12.0), t.ink_soft);
        let w = (ui.available_width() - 56.0).max(40.0);
        ui.allocate_ui(vec2(w, 14.0), |ui| w::tick_meter(ui, t, v, 40, tint, 14.0));
        let (r, _) = ui.allocate_exact_size(vec2(44.0, 16.0), Sense::hover());
        ui.painter().text(r.right_center(), egui::Align2::RIGHT_CENTER, fmt::percent(v), theme::mono(12.0), t.ink);
    });
}
