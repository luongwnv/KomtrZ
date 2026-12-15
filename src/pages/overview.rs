use super::{Ctx, TopMetric, hero, top_apps};
use crate::app::Page;
use crate::fmt;
use crate::icons::Icon;
use crate::theme::{self, Measure, Theme, alpha};
use crate::widgets::{self as w, Zone};
use egui::{Align, Color32, Layout, Sense, Ui, vec2};

pub fn show(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let f = c.f.clone();
    let cpu = &f.s.cpu;
    let whole = (cpu.total * 100.0) as i32;
    let frac = ((cpu.total * 1000.0) as i32) % 10;
    let load = f.s.sys.load_avg.map(|l| l[0]).or(f.s.sys.queue_length).map(|q| format!("{q:.2}")).unwrap_or_else(|| "--".into());
    let temp = f.s.sensors.cpu_temp.map(|c| format!("{c:.0}°")).unwrap_or_else(|| "--".into());
    c.sticky = Some(super::Sticky::hero(
        "Processor load",
        whole.to_string(),
        format!(".{frac}%"),
        vec![
            super::StickyBit::Chip(Icon::Stack, format!("{} processes", f.s.sys.process_count)),
            super::StickyBit::Chip(Icon::Thermometer, temp.clone()),
            super::StickyBit::Chip(Icon::Gauge, load.clone()),
        ],
    ));
    hero(ui, &t, "Processor load", &whole.to_string(), &format!(".{frac}%"), 76.0, None, |ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        w::hero_chip(ui, &t, Some(Icon::Gauge), &load);
        w::hero_chip(ui, &t, Some(Icon::Thermometer), &temp);
        w::hero_chip(ui, &t, Some(Icon::Stack), &format!("{} processes", f.s.sys.process_count));
    });
    let kernel_tint = t.accent_tint(Measure::Cpu);
    let idle: Vec<f64> = f.h.cpu.padded().iter().map(|v| 1.0 - v).collect();
    w::share_timeline(
        ui,
        &t,
        &[
            Zone { label: "User", share: cpu.user, values: f.h.user.padded(), color: t.primary, label_color: t.primary, emphasized: false },
            Zone {
                label: if cfg!(target_os = "macos") { "System" } else { "Kernel" },
                share: cpu.kernel,
                values: f.h.kernel.padded(),
                color: kernel_tint,
                label_color: t.accent_deep,
                emphasized: true,
            },
            Zone {
                label: "Idle",
                share: (1.0 - cpu.total).max(0.0),
                values: idle,
                color: t.ink_faint,
                label_color: t.ink_faint,
                emphasized: false,
            },
        ],
        &c.axis(),
        250.0,
    );
    ui.add_space(4.0);
    tiles(ui, c);
    w::row(ui, 300.0, &[1.0, 1.0], |i, ui| match i {
        0 => memory_card(ui, c),
        _ => network_card(ui, c),
    });
    w::row(ui, 240.0, &[1.0, 1.0, 1.0], |i, ui| match i {
        0 => disk_card(ui, c),
        1 => gpu_card(ui, c),
        _ => power_card(ui, c),
    });
    w::row(ui, 330.0, &[1.0, 1.0], |i, ui| match i {
        0 => top_apps(ui, c, "Using the most CPU", TopMetric::Cpu, 6, true),
        _ => top_apps(ui, c, "Using the most memory", TopMetric::Memory, 6, true),
    });
}

fn shades(t: &Theme, m: Measure) -> (Color32, Color32, Color32) {
    let base = if t.colorful { m.hue(t) } else { t.primary };
    (base, alpha(base, 0.62), alpha(base, 0.32))
}

fn tile(ui: &mut Ui, t: &Theme, label: &str, value: &str, unit: &str, segs: &[(f64, Color32)], caption: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 12.0;
        w::mono_label(ui, label, t.ink_faint);
        w::value_unit_with(ui, value, unit, theme::light(34.0), theme::body(13.0), 6.0, t.ink, t.ink_faint);
        w::segmented_ticks(ui, t, segs, 30, 20.0);
        w::text(ui, caption, theme::body(12.0), t.ink_faint);
    });
}

fn tiles(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let f = c.f.clone();
    let (cpu, mem, disk) = (&f.s.cpu, &f.s.mem, &f.s.disk);
    let (c0, _, c2) = shades(&t, Measure::Cpu);
    let (m0, m1, m2) = shades(&t, Measure::Memory);
    let (d0, d1, _) = shades(&t, Measure::Disk);
    let (g0, _, g2) = shades(&t, Measure::Gpu);
    let (p0, _, _) = shades(&t, Measure::Power);
    let (gpu, power) = (&f.s.gpu, &f.s.power);
    w::card_padded(
        ui,
        &t,
        22.0,
        "",
        None,
        false,
        |_| {},
        |ui| {
            let cols = 5;
            let gap = 44.0;
            let cw = (ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for i in 0..cols {
                    ui.allocate_ui_with_layout(vec2(cw, 120.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(cw);
                        match i {
                            0 => tile(
                                ui,
                                &t,
                                "CPU",
                                &format!("{}", (cpu.total * 100.0) as i32),
                                "%",
                                &[(cpu.user, c0), (cpu.kernel, c2)],
                                &match f.s.sys.load_avg {
                                    Some(l) => format!("Load {:.2} on {} cores", l[0], cpu.per_core.len()),
                                    None => format!("{} logical processors", cpu.per_core.len()),
                                },
                            ),
                            1 => {
                                let total = mem.total.max(1.0);
                                tile(
                                    ui,
                                    &t,
                                    "Memory",
                                    &fmt::gb(mem.used(), 0),
                                    &format!("of {} GB", fmt::gb(mem.total, 0)),
                                    &match &mem.mac {
                                        Some(m) => [(m.app / total, m0), (m.wired / total, m1), (m.compressed / total, m2)],
                                        None => [(mem.in_use / total, m0), (mem.modified / total, m1), (mem.standby / total, m2)],
                                    },
                                    &match &mem.mac {
                                        Some(m) if m.pressure <= 1 => "Low memory pressure".to_string(),
                                        Some(m) => format!("{} memory pressure", m.pressure_title()),
                                        None => format!("{} available", fmt::bytes(mem.available)),
                                    },
                                )
                            }
                            2 => tile(
                                ui,
                                &t,
                                "GPU",
                                &format!("{}", (gpu.device * 100.0) as i32),
                                "%",
                                &[(gpu.three_d, g0), ((gpu.device - gpu.three_d).max(0.0), g2)],
                                &match power.ane_w {
                                    Some(a) if a > 0.05 => format!("Neural Engine {a:.1} W"),
                                    Some(_) => "Neural Engine idle".into(),
                                    None if cfg!(target_os = "linux") && gpu.available => gpu.name.clone(),
                                    None if cfg!(target_os = "linux") => "No GPU reported".into(),
                                    None if gpu.video_decode > 0.005 => format!("Video engine {}", fmt::percent(gpu.video_decode)),
                                    None => "Video engine idle".into(),
                                },
                            ),
                            3 => {
                                let v = disk.system();
                                tile(
                                    ui,
                                    &t,
                                    "Disk",
                                    &v.map(|v| fmt::gb(v.available, 0)).unwrap_or("-".into()),
                                    "GB free",
                                    &[(v.map(|v| v.used_fraction()).unwrap_or(0.0), d1), (0.0, d0)],
                                    &format!("Read {} / write {}", fmt::rate(disk.read_rate), fmt::rate(disk.write_rate)),
                                )
                            }
                            _ => tile(
                                ui,
                                &t,
                                "Power",
                                &power.draw().map(|w| format!("{w:.1}")).unwrap_or("--".into()),
                                "W",
                                &[(power.draw().unwrap_or(0.0) / 40.0, p0)],
                                &match (f.s.sensors.cpu_temp, f.s.sensors.thermal) {
                                    (Some(c), _) => format!("Hottest sensor {c:.0}°C"),
                                    (None, Some(th)) => th.title().to_string(),
                                    _ => power
                                        .battery
                                        .as_ref()
                                        .map(|b| format!("Battery {}", fmt::percent(b.percent)))
                                        .unwrap_or_else(|| power.mode.clone()),
                                },
                            ),
                        }
                    });
                    if i + 1 < cols {
                        let (r, _) = ui.allocate_exact_size(vec2(gap, 120.0), Sense::hover());
                        ui.painter().rect_filled(egui::Rect::from_center_size(r.center(), vec2(1.0, r.height())), 0.0, t.line_soft);
                    }
                }
            });
        },
    );
}

fn open_button(ui: &mut Ui, t: &Theme, page: Page, nav: &mut Option<Page>) {
    if w::square_button(ui, t, Icon::OpenArrow, 30.0, false, false, &format!("Open {}", page.title())).clicked() {
        *nav = Some(page);
    }
}

fn memory_card(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let mem = c.f.s.mem.clone();
    let tint = t.accent_tint(Measure::Memory);
    let mut nav = None;
    w::card_with(
        ui,
        &t,
        "Memory",
        None,
        true,
        |ui| open_button(ui, &t, Page::Memory, &mut nav),
        |ui| {
            let total = mem.total.max(1.0);
            let w_ = ui.available_width().min(340.0);
            ui.vertical_centered(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(w_, 150.0), Sense::hover());
                w::semi_gauge(
                    ui.painter(),
                    &t,
                    rect,
                    &match &mem.mac {
                        Some(m) => [(m.app / total, t.primary), (m.wired / total, tint), (m.compressed / total, t.ink_faint)],
                        None => [(mem.in_use / total, t.primary), (mem.modified / total, tint), (mem.standby / total, t.ink_faint)],
                    },
                    18.0,
                );
                let p = ui.painter();
                p.text(
                    rect.center_bottom() - vec2(0.0, 40.0),
                    egui::Align2::CENTER_CENTER,
                    fmt::percent(mem.load()),
                    theme::semibold(30.0),
                    t.ink,
                );
                let caption = mem.mac.as_ref().map(|m| format!("{} pressure", m.pressure_title())).unwrap_or("Memory load".into());
                p.text(rect.center_bottom() - vec2(0.0, 14.0), egui::Align2::CENTER_CENTER, caption, theme::body(12.0), t.ink_faint);
            });
            ui.add_space((ui.available_height() - 24.0).max(0.0));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                let parts = match &mem.mac {
                    Some(m) => [("App", m.app), ("Wired", m.wired), ("Compressed", m.compressed)],
                    None => [("In use", mem.in_use), ("Modified", mem.modified), ("Standby", mem.standby)],
                };
                for ((label, v), col) in parts.into_iter().zip([t.primary, tint, t.ink_faint]) {
                    w::legend_dot(ui, &t, col, label, Some(&fmt::bytes(v)));
                }
            });
        },
    );
    if nav.is_some() {
        c.nav = nav;
    }
}

fn network_card(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let f = c.f.clone();
    let net = &f.s.net;
    let sub =
        net.primary().map(|i| format!("{} / {}", i.name, i.ipv4.first().cloned().unwrap_or_default())).unwrap_or("Not connected".into());
    let mut nav = None;
    w::card_with(
        ui,
        &t,
        "Network",
        Some(&sub),
        true,
        |ui| open_button(ui, &t, Page::Network, &mut nav),
        |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 28.0;
                for (label, v, col) in [("Download", net.rx_rate, t.primary), ("Upload", net.tx_rate, t.ink_soft)] {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        w::text(ui, label, theme::body(12.0), t.ink_soft);
                        let (n, u) = fmt::net_rate_parts(v);
                        w::value_unit(ui, &t, &n, &u, 28.0, col);
                    });
                }
                if let Some(l) = net.latency {
                    ui.with_layout(Layout::right_to_left(Align::Max), |ui| {
                        ui.with_layout(Layout::top_down(Align::Max), |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            w::text(ui, "Latency", theme::body(12.0), t.ink_soft);
                            w::value_unit(ui, &t, &format!("{l:.0}"), "ms", 20.0, t.ink);
                        });
                    });
                }
            });
            let h = ui.available_height().max(110.0);
            w::mirror_bars(ui, &t, &f.h.rx.padded(), &f.h.tx.padded(), t.tint(Measure::Network), t.ink_faint, h, ("Down", "Up"));
        },
    );
    if nav.is_some() {
        c.nav = nav;
    }
}

fn disk_card(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let f = c.f.clone();
    let disk = &f.s.disk;
    let mut nav = None;
    w::card_with(
        ui,
        &t,
        "Disk",
        disk.system().map(|v| v.title()).as_deref(),
        true,
        |ui| open_button(ui, &t, Page::Disk, &mut nav),
        |ui| {
            if let Some(v) = disk.system() {
                let (n, u) = fmt::bytes_parts(v.available);
                w::value_unit(ui, &t, &n, &format!("{u} free"), 28.0, t.ink);
                w::tick_meter(ui, &t, v.used_fraction(), 48, t.tint(Measure::Disk), 24.0);
                ui.horizontal(|ui| {
                    w::text(ui, format!("{} used", fmt::bytes(v.used())), theme::mono(11.0), t.ink_faint);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        w::text(ui, format!("of {}", fmt::bytes(v.total)), theme::mono(11.0), t.ink_faint);
                    });
                });
            }
            ui.add_space((ui.available_height() - 52.0).max(0.0));
            ui.columns(2, |cols| {
                let (rn, ru) = fmt::rate_parts(disk.read_rate);
                let (wn, wu) = fmt::rate_parts(disk.write_rate);
                w::stat_cell(&mut cols[0], &t, "Read", &rn, &ru, 18.0);
                w::stat_cell(&mut cols[1], &t, "Write", &wn, &wu, 18.0);
            });
        },
    );
    if nav.is_some() {
        c.nav = nav;
    }
}

fn gpu_card(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let f = c.f.clone();
    let g = &f.s.gpu;
    let sub = if g.vram > 0.0 { format!("{} / {}", g.name, fmt::bytes(g.vram)) } else { g.name.clone() };
    let mut nav = None;
    w::card_with(
        ui,
        &t,
        "Graphics",
        Some(&sub),
        true,
        |ui| open_button(ui, &t, Page::Gpu, &mut nav),
        |ui| {
            w::value_unit(ui, &t, &format!("{}", (g.device * 100.0) as i32), "% in use", 28.0, t.ink);
            let h = ui.available_height().max(70.0);
            w::bar_history(ui, &t, &f.h.gpu.padded(), Some(1.0), t.tint(Measure::Gpu), 2.0, h, &fmt::percent);
        },
    );
    if nav.is_some() {
        c.nav = nav;
    }
}

fn power_card(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let f = c.f.clone();
    let p = &f.s.power;
    let mut nav = None;
    w::card_with(
        ui,
        &t,
        "Power & Battery",
        None,
        true,
        |ui| open_button(ui, &t, Page::Power, &mut nav),
        |ui| {
            let draw = p.draw().map(|w| format!("{w:.1}")).unwrap_or("--".into());
            w::value_unit(ui, &t, &draw, "W system", 28.0, t.ink);
            let b = p.battery.as_ref();
            ui.columns(3, |cols| {
                w::stat_cell(&mut cols[0], &t, "Battery", &b.map(|b| format!("{:.0}", b.percent * 100.0)).unwrap_or("-".into()), "%", 16.0);
                w::stat_cell(
                    &mut cols[1],
                    &t,
                    "Health",
                    &b.and_then(|b| b.health()).map(|h| format!("{:.0}", h * 100.0)).unwrap_or("-".into()),
                    "%",
                    16.0,
                );
                w::stat_cell(&mut cols[2], &t, "Cycles", &b.and_then(|b| b.cycles).map(|c| c.to_string()).unwrap_or("-".into()), "", 16.0);
            });
            ui.add_space((ui.available_height() - 26.0).max(0.0));
            ui.horizontal(|ui| {
                w::text(ui, "Power mode", theme::body(12.0), t.ink_soft);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    w::tag(ui, &t, &p.mode, w::Tone::Good, None);
                });
            });
        },
    );
    if nav.is_some() {
        c.nav = nav;
    }
}
