use super::{Ctx, hero};
use crate::fmt;
use crate::theme::{self, Measure, alpha, hex};
use crate::widgets::{self as w, StackSeg, Tone};
use egui::{Color32, Layout, Sense, Ui, vec2};

const PALETTE: [u32; 8] = [0x2F6FD6, 0xEFA15A, 0x2FA58C, 0x8B6CF2, 0xE66AA6, 0x4CCB6E, 0xC9A227, 0x7A7A82];

pub fn show(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let f = c.f.clone();
    let mem = &f.s.mem;
    let tint = t.tint(Measure::Memory);
    let (n, _) = fmt::bytes_parts(mem.used());
    let tone = match &mem.mac {
        Some(m) => match m.pressure {
            2 => Tone::Warn,
            4 => Tone::Bad,
            _ => Tone::Good,
        },
        None if mem.load() < 0.8 => Tone::Good,
        None if mem.load() < 0.92 => Tone::Warn,
        None => Tone::Bad,
    };
    let tag_text = match &mem.mac {
        Some(m) => format!("{} PRESSURE", m.pressure_title().to_uppercase()),
        None => format!("{} LOAD", fmt::percent(mem.load())),
    };
    let caption = match &mem.mac {
        Some(_) => format!("{} of unified memory", fmt::percent(mem.load())),
        None => format!("{} available", fmt::bytes(mem.available)),
    };
    c.sticky = Some(super::Sticky::hero(
        "Memory in use",
        n.clone(),
        format!(" / {} GB", fmt::gb(mem.total, 0)),
        vec![super::StickyBit::Tag(tag_text.clone(), tone)],
    ));
    hero(ui, &t, "Memory in use", &n, &format!(" / {} GB", fmt::gb(mem.total, 0)), 72.0, None, |ui| {
        ui.vertical(|ui| {
            ui.with_layout(Layout::top_down(egui::Align::Max), |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                w::tag(ui, &t, &tag_text, tone, None);
                w::text(ui, &caption, theme::mono(12.0), t.ink_faint);
            });
        });
    });

    if let Some(m) = &mem.mac {
        w::card(ui, &t, "Memory by type", None, false, |ui| {
            w::stack_bar(
                ui,
                &t,
                &[
                    StackSeg { label: "App", value: m.app, color: tint, hatched: false },
                    StackSeg { label: "Wired", value: m.wired, color: alpha(t.primary, 0.7), hatched: false },
                    StackSeg { label: "Compressed", value: m.compressed, color: t.ink_faint, hatched: false },
                    StackSeg { label: "Cached files", value: m.cached, color: tint, hatched: true },
                    StackSeg { label: "Free", value: m.free, color: t.ink_ghost, hatched: true },
                ],
                mem.total,
                34.0,
            );
            ui.columns(5, |cols| {
                cell(&mut cols[0], &t, "App", m.app, tint);
                cell(&mut cols[1], &t, "Wired", m.wired, alpha(t.primary, 0.7));
                cell(&mut cols[2], &t, "Compressed", m.compressed, t.ink_faint);
                cell(&mut cols[3], &t, "Cached files", m.cached, alpha(tint, 0.4));
                cell(&mut cols[4], &t, "Free", m.free, t.ink_ghost);
            });
        });
    } else {
        w::card(ui, &t, "Memory composition", Some("In use, modified, standby and free, as Windows counts them"), false, |ui| {
            w::stack_bar(
                ui,
                &t,
                &[
                    StackSeg { label: "In use", value: mem.in_use, color: tint, hatched: false },
                    StackSeg { label: "Modified", value: mem.modified, color: alpha(t.primary, 0.7), hatched: false },
                    StackSeg { label: "Standby", value: mem.standby, color: tint, hatched: true },
                    StackSeg { label: "Free", value: mem.free, color: t.ink_ghost, hatched: true },
                ],
                mem.total,
                34.0,
            );
            ui.columns(4, |cols| {
                cell(&mut cols[0], &t, "In use", mem.in_use, tint);
                cell(&mut cols[1], &t, "Modified", mem.modified, alpha(t.primary, 0.7));
                cell(&mut cols[2], &t, "Standby", mem.standby, alpha(tint, 0.4));
                cell(&mut cols[3], &t, "Free", mem.free, t.ink_ghost);
            });
        });
    }

    let side = 360.0;
    let main = (ui.available_width() - side - w::GAP).max(side);
    w::row(ui, 520.0, &[main, side], |i, ui| match i {
        0 => by_app(ui, c),
        _ => {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = w::GAP;
                ui.allocate_ui(vec2(ui.available_width(), 190.0), |ui| {
                    let title = if mem.mac.is_some() { "Pressure over time" } else { "Memory load over time" };
                    w::card(ui, &t, title, None, true, |ui| {
                        let h = ui.available_height().max(100.0);
                        w::dot_columns(ui, &t, &f.h.mem.values(), 1.0, tint, h);
                    });
                });
                let bytes = |v: f64| fmt::bytes_parts(v);
                let count = |n: u64| (fmt::number(n), String::new());
                let (title, cells): (&str, Cells) = match &mem.mac {
                    Some(m) => (
                        "Virtual memory",
                        [
                            [("Swap used", bytes(mem.swap_used)), ("Swap size", bytes(mem.swap_total))],
                            [("Page-ins", count(m.page_ins)), ("Swap-outs", count(m.swap_outs))],
                            [("Compressions", count(m.compressions)), ("Page-outs", count(m.page_outs))],
                        ],
                    ),
                    None => (
                        "Commit and pools",
                        [
                            [("Committed", bytes(mem.commit_used)), ("Commit limit", bytes(mem.commit_limit))],
                            [("Paged pool", bytes(mem.paged_pool)), ("Non-paged pool", bytes(mem.nonpaged_pool))],
                            [("Page file used", bytes(mem.swap_used)), ("Page file size", bytes(mem.swap_total))],
                        ],
                    ),
                };
                w::card(ui, &t, title, None, true, |ui| {
                    ui.columns(2, |cols| {
                        for (i, col) in cols.iter_mut().enumerate() {
                            col.spacing_mut().item_spacing.y = 14.0;
                            for row in &cells {
                                let (label, (a, b)) = &row[i];
                                w::stat_cell(col, &t, label, a, b, 18.0);
                            }
                        }
                    });
                });
            });
        }
    });
}

fn cell(ui: &mut Ui, t: &crate::theme::Theme, label: &str, value: f64, color: Color32) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
            ui.painter().rect_filled(r, 2.0, color);
            w::text(ui, label, theme::body(12.0), t.ink_soft);
        });
        let (n, u) = fmt::bytes_parts(value);
        w::value_unit(ui, t, &n, &u, 18.0, t.primary);
    });
}

fn by_app(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let f = c.f.clone();
    let mut groups: Vec<_> = f.groups.iter().collect();
    groups.sort_by(|a, b| b.memory.total_cmp(&a.memory));
    let top: Vec<_> = groups.iter().take(7).collect();
    let rest: f64 = groups.iter().skip(7).map(|g| g.memory).sum();
    let total = f.s.mem.total.max(1.0);
    let mut items: Vec<(f64, Color32)> = top.iter().enumerate().map(|(i, g)| (g.memory, hex(PALETTE[i % PALETTE.len()]))).collect();
    items.push((rest, alpha(t.ink_faint, 0.6)));
    let mut open = None;
    w::card(ui, &t, "Memory by app", Some(&format!("Each cell is about {}", fmt::bytes(total / 260.0))), true, |ui| {
        w::hex_cloud(ui, &t, &items, total, 14.0, 230.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, g) in top.iter().enumerate() {
            let width = ui.available_width();
            let (rect, resp) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
            if i % 2 == 0 {
                ui.painter().rect_filled(rect, 6.0, alpha(t.well, 0.6));
            }
            if resp.hovered() {
                ui.painter().rect_filled(rect, 6.0, alpha(t.ink_ghost, 0.3));
            }
            let mut child = ui.new_child(
                egui::UiBuilder::new().max_rect(rect.shrink2(vec2(10.0, 0.0))).layout(Layout::left_to_right(egui::Align::Center)),
            );
            let (dot, _) = child.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
            child.painter().circle_filled(dot.center(), 4.0, hex(PALETTE[i % PALETTE.len()]));
            w::avatar(&mut child, &t, &g.name, &g.exe, 18.0);
            w::text(&mut child, &g.name, theme::body(13.0), t.ink);
            w::tag(&mut child, &t, &fmt::percent(g.memory / total), Tone::Neutral, Some(46.0));
            child.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                w::text(ui, fmt::bytes(g.memory), theme::mono(12.0), t.ink);
            });
            if resp.clicked() {
                open = Some(g.top_pid);
            }
        }
        ui.horizontal(|ui| {
            ui.set_height(32.0);
            ui.add_space(10.0);
            let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
            ui.painter().circle_filled(dot.center(), 4.0, alpha(t.ink_faint, 0.6));
            ui.add_space(2.0);
            w::text(ui, format!("{} other apps and services", groups.len().saturating_sub(7)), theme::body(13.0), t.ink_soft);
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(10.0);
                w::text(ui, fmt::bytes(rest), theme::mono(12.0), t.ink);
            });
        });
    });
    if let Some(pid) = open {
        c.show_process(pid);
    }
}

type Cells = [[(&'static str, (String, String)); 2]; 3];
