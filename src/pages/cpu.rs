use super::{Ctx, TopMetric, hero, stat_block, top_apps};
use crate::fmt;
use crate::theme::Measure;
use crate::widgets::{self as w, Series};
use egui::Ui;

pub fn show(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let f = c.f.clone();
    let cpu = &f.s.cpu;
    let tint = t.accent_tint(Measure::Cpu);
    let mac = cfg!(target_os = "macos");
    let kernel_label = if mac { "System" } else { "Kernel" };
    let caption = match (cpu.perf_cores, cpu.eff_cores) {
        (Some(pc), Some(ec)) => format!("{} / {pc} performance + {ec} efficiency cores", c.machine.cpu_brand),
        _ => format!("{} / {} cores, {} logical processors", c.machine.cpu_brand, c.machine.cores_physical, c.machine.cores_logical),
    };
    c.sticky = Some(super::Sticky::hero(
        "Processor load",
        format!("{}", (cpu.total * 100.0) as i32),
        "%",
        vec![super::StickyBit::Text(format!(
            "User {} / {kernel_label} {} / Idle {}",
            fmt::percent(cpu.user),
            fmt::percent(cpu.kernel),
            fmt::percent((1.0 - cpu.total).max(0.0))
        ))],
    ));
    hero(ui, &t, "Processor load", &format!("{}", (cpu.total * 100.0) as i32), "%", 72.0, Some(&caption), |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        stat_block(ui, &t, "Idle", &fmt::percent((1.0 - cpu.total).max(0.0)), t.ink_faint);
        stat_block(ui, &t, kernel_label, &fmt::percent(cpu.kernel), tint);
        stat_block(ui, &t, "User", &fmt::percent(cpu.user), t.primary);
    });

    let axis = c.axis();
    let sub = if mac { "User and system share of all cores" } else { "Total and kernel share of all processors" };
    w::card(ui, &t, "Load over time", Some(sub), false, |ui| {
        let total = f.h.cpu.padded();
        let kernel = f.h.kernel.padded();
        w::area_chart(
            ui,
            &t,
            &[Series { values: &total, color: t.primary, fill: 0.08 }, Series { values: &kernel, color: tint, fill: 0.12 }],
            1.0,
            180.0,
            &fmt::percent,
        );
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            w::legend_dot(ui, &t, t.primary, "Total", None);
            w::legend_dot(ui, &t, tint, kernel_label, None);
        });
        w::axis_row(ui, &t, &axis);
    });

    w::row(ui, 230.0, &[1.0, 1.0], |i, ui| match i {
        0 => {
            let sub = if cpu.freq_mhz > 0 { format!("Base speed {:.2} GHz", cpu.freq_mhz as f64 / 1000.0) } else { String::new() };
            let (title, sub) =
                if cpu.kinds.is_empty() { ("Logical processors", sub) } else { ("Cores", "E = efficiency, P = performance".to_string()) };
            w::card(ui, &t, title, (!sub.is_empty()).then_some(sub.as_str()), true, |ui| {
                let h = ui.available_height().max(120.0);
                w::core_bars(ui, &t, &cpu.per_core, &cpu.kinds, tint, h);
            });
        }
        _ => {
            let (title, sub) = if mac {
                ("Core heatmap", "Each row is a core, newest on the right")
            } else {
                ("Processor heatmap", "Each row is a logical processor, newest on the right")
            };
            w::card(ui, &t, title, Some(sub), true, |ui| {
                let rows: Vec<Vec<f64>> = f.h.cores.iter().map(|h| h.padded()).collect();
                let h = ui.available_height().max(120.0);
                w::dot_matrix(ui, &t, &rows, tint, h);
            });
        }
    });

    w::row(ui, 200.0, &[1.0, 1.0], |i, ui| match i {
        0 => {
            let s = &f.s.sys;
            let threads = f.thread_total().map(fmt::number).unwrap_or("-".into());
            if let Some(l) = s.load_avg {
                w::card(ui, &t, "Load average", None, true, |ui| {
                    ui.columns(3, |cols| {
                        for (col, (label, v)) in cols.iter_mut().zip(["1 minute", "5 minutes", "15 minutes"].into_iter().zip(l)) {
                            w::stat_cell(col, &t, label, &format!("{v:.2}"), "", 22.0);
                        }
                    });
                    w::divider(ui, &t);
                    ui.columns(3, |cols| {
                        w::stat_cell(&mut cols[0], &t, "Processes", &s.process_count.to_string(), "", 22.0);
                        w::stat_cell(&mut cols[1], &t, "Threads", &threads, "", 22.0);
                        w::stat_cell(&mut cols[2], &t, "Uptime", &fmt::duration(s.uptime), "", 22.0);
                    });
                });
                return;
            }
            w::card(ui, &t, "System", None, true, |ui| {
                ui.columns(3, |cols| {
                    w::stat_cell(&mut cols[0], &t, "Processes", &s.process_count.to_string(), "", 22.0);
                    w::stat_cell(&mut cols[1], &t, "Threads", &threads, "", 22.0);
                    w::stat_cell(&mut cols[2], &t, "Handles", &s.handle_count.map(fmt::number).unwrap_or("-".into()), "", 22.0);
                });
                w::divider(ui, &t);
                ui.columns(3, |cols| {
                    w::stat_cell(&mut cols[0], &t, "Up time", &fmt::duration(s.uptime), "", 22.0);
                    w::stat_cell(
                        &mut cols[1],
                        &t,
                        "Queue length",
                        &s.queue_length.map(|q| format!("{q:.0}")).unwrap_or("-".into()),
                        "",
                        22.0,
                    );
                    w::stat_cell(&mut cols[2], &t, "Speed", &format!("{:.2}", cpu.freq_mhz as f64 / 1000.0), "GHz", 22.0);
                });
            });
        }
        _ => super::temperature_panel(ui, &t, &f.s.sensors, 8),
    });

    top_apps(ui, c, "CPU by app", TopMetric::Cpu, 10, false);
}
