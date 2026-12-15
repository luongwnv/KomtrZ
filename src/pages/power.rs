use super::{Ctx, TopMetric, hero, top_apps};
use crate::data::Battery;
use crate::fmt;
use crate::icons::Icon;
use crate::theme::{self, Measure, Theme};
use crate::widgets::{self as w, Series, Tone};
use egui::{Sense, Ui, vec2};

fn watts(v: Option<f64>) -> String {
    v.map(|w| format!("{w:.1}")).unwrap_or_else(|| "--".into())
}

pub fn show(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let f = c.f.clone();
    let p = &f.s.power;
    let tint = t.tint(Measure::Power);
    let linux = cfg!(target_os = "linux");
    let caption = if p.soc_w().is_some() && linux {
        "Processor package and memory, measured by RAPL"
    } else if p.soc_w().is_some() {
        "CPU, GPU, Neural Engine and memory, measured by the chip"
    } else if p.draw().is_some() {
        "Whole system, measured by the battery while unplugged"
    } else if p.battery.is_some() && linux {
        "The battery reports power draw only while unplugged"
    } else if p.battery.is_some() {
        "Windows reports power draw from the battery only while unplugged"
    } else if linux {
        "No battery, and the processor energy counters are readable only by root"
    } else {
        "This PC has no battery to measure power draw"
    };
    c.sticky =
        Some(super::Sticky::hero("Power draw", watts(p.draw()), " W", vec![super::StickyBit::Tag(p.mode.to_uppercase(), Tone::Good)]));
    hero(ui, &t, "Power draw", &watts(p.draw()), " W", 72.0, Some(caption), |ui| {
        ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            w::tag(ui, &t, &p.mode.to_uppercase(), Tone::Good, None);
            if p.saver {
                w::text(ui, "Energy saver on", theme::mono(12.0), t.ink_faint);
            }
        });
    });

    let hist = f.h.power.padded();
    let seen: Vec<f64> = hist.iter().copied().filter(|v| *v > 0.0).collect();
    let peak = seen.iter().copied().fold(0.0, f64::max);
    let avg = if seen.is_empty() { 0.0 } else { seen.iter().sum::<f64>() / seen.len() as f64 };
    w::card(ui, &t, "Power over time", None, false, |ui| {
        ui.columns(4, |cols| {
            w::stat_cell(&mut cols[0], &t, "Now", &watts(p.draw()), "W", 20.0);
            w::stat_cell(&mut cols[1], &t, "Average", &format!("{avg:.2}"), "W", 20.0);
            w::stat_cell(&mut cols[2], &t, "Peak", &format!("{peak:.2}"), "W", 20.0);
            w::stat_cell(&mut cols[3], &t, "Power mode", &p.mode, "", 20.0);
        });
        let max = (peak * 1.2).max(5.0);
        w::area_chart(ui, &t, &[Series { values: &hist, color: tint, fill: 0.12 }], max, 140.0, &|v| format!("{v:.2} W"));
    });

    w::row(ui, 330.0, &[1.0, 1.0], |i, ui| match i {
        0 => match &p.battery {
            Some(b) => battery_card(ui, &t, b, tint),
            None => source_card(ui, &t, p.on_ac, &p.mode),
        },
        _ => wake_card(ui, c),
    });

    w::row(ui, 330.0, &[1.0, 1.0], |i, ui| match i {
        0 => top_apps(ui, c, "Energy by app", TopMetric::Cpu, 8, true),
        _ => {
            super::temperature_panel(ui, &t, &f.s.sensors, 8);
        }
    });
}

fn battery_card(ui: &mut Ui, t: &Theme, b: &Battery, tint: egui::Color32) {
    let sub = if b.charging {
        "Charging"
    } else if b.on_ac {
        "On power adapter"
    } else {
        "On battery"
    };
    w::card(ui, t, "Battery", Some(sub), true, |ui| {
        ui.horizontal(|ui| {
            w::big_value(ui, t, &format!("{}", (b.percent * 100.0).round() as i32), "%", 48.0);
            if let Some(secs) = b.time_remaining {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Max), |ui| {
                    ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                        w::text(ui, if b.charging { "Until full" } else { "Remaining" }, theme::body(12.0), t.ink_soft);
                        w::text(ui, fmt::duration(secs), theme::body(18.0), t.ink);
                    });
                });
            }
        });
        let color = if b.percent < 0.2 { t.danger } else { tint };
        w::tick_meter(ui, t, b.percent, 50, color, 18.0);
        let opt = |v: Option<f64>, d: usize| v.map(|x| format!("{x:.d$}")).unwrap_or_else(|| "-".into());
        ui.columns(2, |cols| {
            cols[0].spacing_mut().item_spacing.y = 12.0;
            cols[1].spacing_mut().item_spacing.y = 12.0;
            w::stat_cell(&mut cols[0], t, "Health", &opt(b.health().map(|h| h * 100.0), 0), "%", 18.0);
            w::stat_cell(&mut cols[1], t, "Cycles", &b.cycles.map(|c| c.to_string()).unwrap_or_else(|| "-".into()), "", 18.0);
            w::stat_cell(&mut cols[0], t, "Capacity", &opt(b.full_mwh, 0), "mWh", 18.0);
            if let Some(d) = b.design_mwh {
                w::text(&mut cols[0], format!("design {d:.0} mWh"), theme::mono(11.0), t.ink_faint);
            }
            w::stat_cell(&mut cols[1], t, "Temperature", &opt(b.temperature, 1), "C", 18.0);
            w::stat_cell(&mut cols[0], t, "Battery flow", &opt(b.rate_w, 1), "W", 18.0);
            w::stat_cell(&mut cols[1], t, "Adapter", if b.on_ac { "On" } else { "-" }, "", 18.0);
        });
    });
}

fn source_card(ui: &mut Ui, t: &Theme, on_ac: bool, mode: &str) {
    let sub = if cfg!(target_os = "linux") { "No battery found" } else { "This PC has no battery" };
    w::card(ui, t, "Power source", Some(sub), true, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
            w::icon_glyph(ui.painter(), r.center(), Icon::Power, 28.0, t.ink);
            ui.vertical(|ui| {
                w::text(ui, "Power adapter", theme::medium(13.0), t.ink);
                w::text(ui, if on_ac { "Plugged in" } else { "Unknown" }, theme::mono(12.0), t.ink_faint);
            });
        });
        ui.columns(2, |cols| {
            w::stat_cell(&mut cols[0], t, "Power mode", mode, "", 18.0);
            w::stat_cell(&mut cols[1], t, "Source", if on_ac { "AC" } else { "-" }, "", 18.0);
        });
    });
}

fn wake_card(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let f = c.f.clone();
    let reqs = f.s.power.requests.as_ref();
    let linux = cfg!(target_os = "linux");
    let sub = match reqs {
        None if linux => "systemd-inhibit is not available.".to_string(),
        None => "Reading these needs administrator rights.".to_string(),
        Some(r) if r.is_empty() => "Nothing keeps the PC from sleeping.".to_string(),
        Some(r) => {
            let mut names: Vec<&str> = r.iter().map(|x| x.process.as_str()).collect();
            names.sort();
            names.dedup();
            format!("{} processes", names.len())
        }
    };
    w::card(ui, &t, "Keeping awake", Some(&sub), true, |ui| {
        let Some(reqs) = reqs else {
            if linux {
                w::empty_state(ui, &t, Icon::Power, "No inhibitor list", "KomtrZ lists sleep inhibitors with systemd-inhibit.");
            } else {
                w::empty_state(ui, &t, Icon::Power, "Run KomtrZ as administrator", "Windows only lists power requests to administrators.");
            }
            return;
        };
        ui.spacing_mut().item_spacing.y = 2.0;
        for r in reqs {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
            if resp.hovered() {
                ui.painter().rect_filled(rect, 8.0, theme::alpha(t.ink_ghost, 0.3));
            }
            let mut row = ui.new_child(
                egui::UiBuilder::new().max_rect(rect.shrink2(vec2(8.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            row.spacing_mut().item_spacing.x = 10.0;
            w::avatar(&mut row, &t, &r.process, &r.exe, 20.0);
            row.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                w::text(ui, &r.process, theme::body(13.0), t.ink);
                if !r.reason.is_empty() {
                    w::text(ui, &r.reason, theme::mono(11.0), t.ink_faint);
                }
            });
            row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (label, tone) = if r.display { ("DISPLAY", Tone::Warn) } else { ("SYSTEM", Tone::Neutral) };
                w::tag(ui, &t, label, tone, Some(68.0));
            });
        }
    });
}
