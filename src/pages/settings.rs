use super::Ctx;
use crate::icons::Icon;
use crate::settings::{Appearance, BarMeasure, BarStyle, Settings};
use crate::theme::{self, ACCENTS, Measure, PRIMARIES, Theme, hex};
use crate::widgets::{self as w, icon_glyph};
use egui::{Align, Align2, Color32, CursorIcon, Layout, Rect, Sense, Stroke, Ui, pos2, vec2};

fn row(ui: &mut Ui, t: &Theme, title: &str, note: &str, control: impl FnOnce(&mut Ui)) {
    ui.add_space(4.0);
    let width = ui.available_width();
    ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        control(ui);
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                w::text(ui, title, theme::body(13.0), t.ink);
                if !note.is_empty() {
                    ui.add(egui::Label::new(egui::RichText::new(note).font(theme::body(12.0)).color(t.ink_faint)).wrap());
                }
            });
        });
    });
    ui.add_space(4.0);
}

fn swatch(ui: &mut Ui, t: &Theme, color: Option<Color32>, on: bool, tip: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
    let p = ui.painter();
    match color {
        Some(c) => {
            p.circle_filled(r.center(), 11.0, c);
        }
        None => {
            p.circle_filled(r.center(), 11.0, Color32::WHITE);
            let half: Vec<egui::Pos2> = (0..=24)
                .map(|i| {
                    let a = std::f32::consts::FRAC_PI_2 + i as f32 / 24.0 * std::f32::consts::PI;
                    r.center() + vec2(a.cos(), a.sin()) * 11.0
                })
                .collect();
            p.add(egui::Shape::convex_polygon(half, hex(0x0B0B0D), Stroke::NONE));
            p.circle_stroke(r.center(), 11.0, Stroke::new(1.0, t.line));
        }
    }
    if on {
        p.circle_stroke(r.center(), 14.0, Stroke::new(2.0, t.ink));
    }
    resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip).clicked()
}

fn custom_color(ui: &mut Ui, value: &mut u32, current: Color32) {
    let mut rgb = [current.r(), current.g(), current.b()];
    if ui.color_edit_button_srgb(&mut rgb).on_hover_text("Custom color").changed() {
        let v = ((rgb[0] as u32) << 16) | ((rgb[1] as u32) << 8) | rgb[2] as u32;
        *value = if v == 0 { 1 } else { v };
    }
}

fn dropdown(ui: &mut Ui, t: &Theme, label: &str, width: f32, options: &[&str]) {
    let (r, resp) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(r, 10.0, t.raised);
    p.text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, label, theme::medium(13.0), t.ink);
    icon_glyph(p, pos2(r.right() - 16.0, r.center().y), Icon::ChevronDown, 11.0, t.ink_soft);
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    egui::Popup::menu(&resp).show(|ui| {
        ui.set_min_width(width);
        for o in options {
            let _ = ui.selectable_label(*o == label, *o);
        }
    });
}

fn measure_hue(m: BarMeasure, t: &Theme) -> Color32 {
    let tt = Theme { colorful: true, ..*t };
    match m {
        BarMeasure::Cpu => Measure::Cpu.hue(&tt),
        BarMeasure::Memory => Measure::Memory.hue(&tt),
        BarMeasure::Disk => Measure::Disk.hue(&tt),
        BarMeasure::Network => Measure::Network.hue(&tt),
        BarMeasure::Gpu => Measure::Gpu.hue(&tt),
        BarMeasure::Power => Measure::Power.hue(&tt),
        BarMeasure::Temperature => hex(0xEF4B4B),
    }
}

fn general(ui: &mut Ui, t: &Theme, s: &mut Settings) {
    w::card(ui, t, "General", None, false, |ui| {
        ui.spacing_mut().item_spacing.y = 12.0;
        row(ui, t, "Update every", "How often KomtrZ measures the computer.", |ui| {
            let mut iv = (s.interval * 2.0).round() as i32;
            if w::pill_picker(ui, t, &mut iv, &[(1, "0.5s"), (2, "1s"), (4, "2s"), (10, "5s")], true) {
                s.interval = iv as f64 / 2.0;
            }
        });
        row(ui, t, "Appearance", "", |ui| {
            w::pill_picker(
                ui,
                t,
                &mut s.appearance,
                &[(Appearance::System, "Same as System"), (Appearance::Light, "Light"), (Appearance::Dark, "Dark")],
                true,
            );
        });
        ui.add_space(4.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            w::text(ui, "Primary color", theme::body(13.0), t.ink);
            w::text(ui, "The main color of graphs, gauges and meters.", theme::body(12.0), t.ink_faint);
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.add_space(3.0);
            if swatch(ui, t, None, s.primary == 0, "Auto: black in light mode, white in dark mode") {
                s.primary = 0;
            }
            for (name, v) in PRIMARIES {
                if swatch(ui, t, Some(hex(v)), s.primary == v, name) {
                    s.primary = v;
                }
            }
            custom_color(ui, &mut s.primary, t.primary);
        });
        ui.add_space(8.0);
        w::text(ui, "Accent color", theme::body(13.0), t.ink);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.add_space(3.0);
            for (name, v) in ACCENTS {
                if swatch(ui, t, Some(hex(v)), s.accent == v, name) {
                    s.accent = v;
                }
            }
            custom_color(ui, &mut s.accent, t.accent);
        });
        ui.add_space(4.0);
        row(ui, t, "Colorful", "Light the meters, graphs and gauges in each measure's color.", |ui| {
            w::toggle(ui, t, &mut s.colorful);
        });
        row(ui, t, "Language", "", |ui| dropdown(ui, t, "English", 190.0, &["English"]));
        row(ui, t, "Network speeds in", "", |ui| {
            w::pill_picker(ui, t, &mut s.net_bits, &[(false, "Bytes/s"), (true, "Bits/s")], true);
        });
        row(ui, t, "Open at login", "Starts in the background, without opening its window.", |ui| {
            w::toggle(ui, t, &mut s.open_at_login);
        });
        let close_note = if cfg!(target_os = "macos") {
            "With items in the menu bar, closing the window keeps KomtrZ running there."
        } else {
            "Closing the window hides KomtrZ to the notification area."
        };
        if !cfg!(target_os = "linux") {
            row(ui, t, "Keep running when closed", close_note, |ui| {
                w::toggle(ui, t, &mut s.close_to_tray);
            });
        }
        if !cfg!(target_os = "macos") {
            row(
                ui,
                t,
                "Product photo from manufacturer",
                "Looks up this PC's model on the Lenovo or ASUS website and saves the picture. Sends only the model name or machine type, never the serial number.",
                |ui| {
                    w::toggle(ui, t, &mut s.machine_photo_online);
                },
            );
        }
    });
}

fn menu_bar(ui: &mut Ui, t: &Theme, s: &mut Settings) {
    let (title, subtitle) = if cfg!(target_os = "macos") {
        ("Menu Bar", "Each measure is an item of its own.")
    } else {
        ("Notification Area", "The icon shows live bars for one measure.")
    };
    w::card(ui, t, title, Some(subtitle), false, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if !cfg!(target_os = "macos") {
            row(ui, t, "Show icon", "", |ui| {
                w::toggle(ui, t, &mut s.tray_icon);
            });
        }
        let count = s.menu_bar.len();
        for m in BarMeasure::ALL {
            let idx = s.menu_bar.iter().position(|x| *x == m);
            let mut on = idx.is_some();
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
            let p = ui.painter();
            p.circle_filled(pos2(r.left() + 4.0, r.center().y), 4.0, measure_hue(m, t));
            p.text(pos2(r.left() + 18.0, r.center().y), Align2::LEFT_CENTER, m.title(), theme::body(13.0), t.ink);
            let tr = Rect::from_min_size(pos2(r.right() - 40.0, r.center().y - 11.0), vec2(40.0, 22.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(tr).layout(Layout::left_to_right(Align::Center)));
            if w::toggle(&mut child, t, &mut on) {
                if on {
                    if !cfg!(target_os = "macos") {
                        s.menu_bar.clear();
                    }
                    s.menu_bar.push(m);
                } else {
                    s.menu_bar.retain(|x| *x != m);
                }
            }
            if let Some(i) = idx
                && cfg!(target_os = "macos")
            {
                for (k, (icon, d)) in [(Icon::ArrowUp, -1i32), (Icon::ArrowDown, 1)].into_iter().enumerate() {
                    let enabled = if d < 0 { i > 0 } else { i + 1 < count };
                    let br = Rect::from_center_size(pos2(r.right() - 84.0 + k as f32 * 23.0, r.center().y), vec2(20.0, 20.0));
                    let resp = ui.interact(
                        br,
                        ui.scope_id().with(("bar-move", m as u8, k)),
                        if enabled { Sense::click() } else { Sense::hover() },
                    );
                    icon_glyph(ui.painter(), br.center(), icon, 13.0, if enabled { t.ink } else { t.ink_ghost });
                    if enabled && resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        let j = (i as i32 + d) as usize;
                        s.menu_bar.swap(i, j);
                    }
                }
            }
        }
        if s.menu_bar.is_empty() {
            w::text(ui, "Turn on a measure to show it in the menu bar.", theme::body(12.0), t.ink_faint);
        }
        ui.add_space(10.0);
        w::divider(ui, t);
        ui.add_space(10.0);
        if cfg!(target_os = "macos") {
            row(ui, t, "Show names", "Name each measure next to its value, as CPU or MEM.", |ui| {
                w::toggle(ui, t, &mut s.menu_bar_names);
            });
            ui.add_space(12.0);
            row(ui, t, "Style", "", |ui| {
                w::pill_picker(
                    ui,
                    t,
                    &mut s.menu_bar_style,
                    &[(BarStyle::Value, "Value"), (BarStyle::Graph, "Graph"), (BarStyle::Both, "Both")],
                    true,
                );
            });
        }
    });
}

fn about(ui: &mut Ui, t: &Theme) {
    w::card(ui, t, "About KomtrZ", None, false, |ui| {
        ui.spacing_mut().item_spacing.y = 10.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
            crate::app::logo_mark(ui.painter(), t, r);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                w::text(ui, format!("KomtrZ {}", env!("CARGO_PKG_VERSION")), theme::medium(13.0), t.ink);
                w::text(ui, "A native system monitor written in Rust.", theme::body(12.0), t.ink_faint);
            });
        });
        w::divider(ui, t);
        row(ui, t, "Created by", "luongwnv", |ui| {
            if w::pill_button(ui, t, "GitHub", Some(Icon::OpenArrow), false, false, true).clicked() {
                crate::data::open_url("https://github.com/luongwnv");
            }
        });
    });
}

pub fn show(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let s = &mut *c.settings;
    let width = ui.available_width();
    let col = (width - w::GAP) / 2.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = w::GAP;
        ui.allocate_ui_with_layout(vec2(col, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(col);
            ui.spacing_mut().item_spacing.y = w::GAP;
            general(ui, &t, s);
            if cfg!(target_os = "macos") {
                w::card(ui, &t, "Permissions", None, false, |ui| {
                    row(ui, &t, "Full Disk Access", "Lets Cleanup empty the Trash and Storage Map measure protected folders.", |ui| {
                        if w::pill_button(ui, &t, "Open System Settings", None, false, false, true).clicked() {
                            crate::data::open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles");
                        }
                    });
                });
            }
        });
        ui.allocate_ui_with_layout(vec2(col, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(col);
            ui.spacing_mut().item_spacing.y = w::GAP;
            if !cfg!(target_os = "linux") {
                menu_bar(ui, &t, s);
            }
            about(ui, &t);
        });
    });
}
