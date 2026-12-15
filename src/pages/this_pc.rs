use super::Ctx;
use crate::fmt;
use crate::theme;
use crate::widgets as w;
use egui::{Sense, Ui, vec2};

pub fn show(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let m = c.machine;
    let f = c.f.clone();
    w::card(ui, &t, "", None, false, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_width(260.0);
                let (r, _) = ui.allocate_exact_size(vec2(260.0, 190.0), Sense::hover());
                w::machine_image(ui, &t, r.shrink(10.0), m);
                ui.vertical_centered(|ui| crate::features::machine_photo::photo_button(ui, &t, c.settings));
            });
            ui.add_space(20.0);
            ui.vertical(|ui| {
                ui.add_space(30.0);
                ui.spacing_mut().item_spacing.y = 6.0;
                w::mono_label(ui, m.form.title(), t.ink_faint);
                w::text(ui, m.display_model(), theme::light(36.0), t.ink);
                if !m.family.is_empty() && !m.display_model().contains(&m.family) {
                    w::text(ui, &m.family, theme::body(14.0), t.ink_soft);
                }
                w::text(ui, &m.os, theme::body(14.0), t.ink_soft);
                w::text(ui, format!("Up for {}", fmt::uptime_long(f.s.sys.uptime)), theme::mono(12.0), t.ink_faint);
            });
        });
    });
    w::row(ui, 300.0, &[1.0, 1.0], |i, ui| match i {
        0 => {
            w::card(ui, &t, "Device", None, true, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                w::key_value(ui, &t, "Device name", &m.host);
                w::key_value(ui, &t, "Manufacturer", if m.manufacturer.is_empty() { "-" } else { &m.manufacturer });
                w::key_value(ui, &t, "Model", if m.model.is_empty() { "-" } else { &m.model });
                w::key_value(ui, &t, "Family", if m.family.is_empty() { "-" } else { &m.family });
                w::key_value(ui, &t, "Form factor", m.form.title());
                w::key_value(ui, &t, "Data source", c.source);
                if !m.photo_source.is_empty() {
                    w::key_value(ui, &t, "Photo", &m.photo_source);
                }
            });
        }
        _ => {
            w::card(ui, &t, "Hardware and software", None, true, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                w::key_value(ui, &t, "Processor", &m.cpu_brand);
                w::key_value(ui, &t, "Cores", &format!("{} cores / {} logical", m.cores_physical, m.cores_logical));
                w::key_value(ui, &t, "Memory", &fmt::bytes(m.memory));
                let storage: f64 = f.s.disk.volumes.iter().filter(|v| !v.removable).map(|v| v.total).sum();
                w::key_value(ui, &t, "Storage", &fmt::bytes(storage));
                w::key_value(ui, &t, "System", &m.os);
                w::key_value(ui, &t, "Build", if m.os_build.is_empty() { "-" } else { &m.os_build });
            });
        }
    });
}
