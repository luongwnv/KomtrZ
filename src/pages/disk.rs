use super::{Ctx, hero};
use crate::data::Proc;
use crate::fmt;
use crate::icons::Icon;
use crate::theme::{self, Measure};
use crate::widgets::{self as w, icon_glyph};
use egui::{Align, CursorIcon, Frame, Layout, Margin, Sense, Ui, vec2};

pub fn show(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let f = c.f.clone();
    let disk = &f.s.disk;
    let tint = t.tint(Measure::Disk);
    if let Some(v) = disk.system() {
        let (n, u) = fmt::bytes_parts(v.available);
        let caption = format!("{} used of {} / {}", fmt::bytes(v.used()), fmt::bytes(v.total), v.fs);
        c.sticky = Some(super::Sticky::hero(
            format!("Free on {}", v.title()),
            n.clone(),
            format!(" {u}"),
            vec![super::StickyBit::Text(format!("Read {} / write {}", fmt::rate(disk.read_rate), fmt::rate(disk.write_rate)))],
        ));
        hero(ui, &t, &format!("Free on {}", v.title()), &n, &format!(" {u}"), 72.0, Some(&caption), |_| {});
        w::tick_meter(ui, &t, v.used_fraction(), 120, tint, 30.0);
    }

    w::card(ui, &t, "Disk activity", Some("Reading above, writing below"), false, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 32.0;
            for (label, rate, color) in [("Reading", disk.read_rate, t.primary), ("Writing", disk.write_rate, t.ink_faint)] {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(2.0, 12.0), Sense::hover());
                        ui.painter().rect_filled(r, 0.0, color);
                        w::text(ui, label, theme::body(12.0), t.ink_soft);
                    });
                    let (n, u) = fmt::rate_parts(rate);
                    w::value_unit(ui, &t, &n, &u, 26.0, t.ink);
                });
            }
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                ui.vertical(|ui| {
                    ui.with_layout(Layout::top_down(Align::Max), |ui| {
                        w::text(ui, "Since KomtrZ started", theme::body(12.0), t.ink_soft);
                        w::text(
                            ui,
                            format!("{} read / {} written", fmt::bytes(disk.total_read), fmt::bytes(disk.total_written)),
                            theme::mono(12.0),
                            t.ink,
                        );
                    });
                });
            });
        });
        w::mirror_bars(ui, &t, &f.h.read.padded(), &f.h.write.padded(), tint, t.ink_faint, 160.0, ("Read", "Write"));
    });

    let rows = disk.volumes.len().max(1) as f32;
    let height = (rows * 86.0 + 70.0).max(300.0);
    w::row(ui, height, &[1.0, 1.0], |i, ui| match i {
        0 => {
            w::card(ui, &t, "Volumes", Some(&format!("{} mounted", disk.volumes.len())), true, |ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                for v in &disk.volumes {
                    Frame::new().fill(t.raised).corner_radius(12.0).inner_margin(Margin::same(12)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 8.0;
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(22.0, 30.0), Sense::hover());
                            icon_glyph(ui.painter(), r.center(), Icon::Disk, 16.0, t.ink);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                w::text(ui, v.title(), theme::medium(13.0), t.ink);
                                let kind = if v.removable { "Removable".to_string() } else { v.kind.clone() };
                                w::text(ui, format!("{} / {}", v.fs, kind), theme::mono(11.0), t.ink_faint);
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                w::text(ui, format!("{} free", fmt::bytes(v.available)), theme::mono(12.0), t.ink);
                            });
                        });
                        w::tick_meter(ui, &t, v.used_fraction(), 60, tint, 12.0);
                    });
                }
            });
        }
        _ => top_io(ui, c),
    });
}

fn top_io(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let f = c.f.clone();
    let mut procs: Vec<&Proc> = f.s.procs.iter().filter(|p| p.read_rate + p.write_rate > 0.0).collect();
    procs.sort_by(|a, b| (b.read_rate + b.write_rate).total_cmp(&(a.read_rate + a.write_rate)));
    procs.truncate(8);
    let mut open = None;
    w::card(ui, &t, "Reading and writing the most", Some("Per-process I/O includes file, network and device traffic"), true, |ui| {
        if procs.is_empty() {
            w::empty_state(ui, &t, Icon::Disk, "Nothing right now", "No process is busy here at the moment.");
            return;
        }
        ui.spacing_mut().item_spacing.y = 2.0;
        for p in procs {
            let width = ui.available_width();
            let (rect, resp) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(rect, 8.0, crate::theme::alpha(t.ink_ghost, 0.35));
            }
            let mut child =
                ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(8.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
            w::avatar(&mut child, &t, &p.app_name(), &p.exe, 20.0);
            w::text(&mut child, &p.name, theme::body(13.0), t.ink);
            w::text(&mut child, p.pid.to_string(), theme::mono(11.0), t.ink_faint);
            child.with_layout(Layout::right_to_left(Align::Center), |ui| {
                w::text(ui, format!("{} / {}", fmt::rate(p.read_rate), fmt::rate(p.write_rate)), theme::mono(12.0), t.ink);
            });
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                open = Some(p.pid);
            }
        }
    });
    if let Some(pid) = open {
        c.show_process(pid);
    }
}
