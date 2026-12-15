use super::Ctx;
use crate::features::activity::{self as act, MONTHS, Store, WEEKDAYS, civil_from_days, date_text, duration, weekday};
use crate::theme::{self, RADIUS, Theme, alpha, hex};
use crate::widgets::{self as w, Tone};
use egui::{Align, Align2, Color32, CursorIcon, Frame, Layout, Margin, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use parking_lot::Mutex;

const PEAK: Color32 = hex(0xE5532D);
const WEEKS: i32 = 53;
const GAP: f32 = 3.0;
const LABEL_W: f32 = 34.0;
const MONTH_H: f32 = 18.0;

static SELECTED: Mutex<Option<i32>> = Mutex::new(None);

pub fn show(ui: &mut Ui, c: &mut Ctx) {
    act::start(ui.ctx());
    let t = c.t;
    let today = act::today().day;
    let first = today - weekday(today) as i32 - (WEEKS - 1) * 7;
    let mut selected = SELECTED.lock().unwrap_or(today);

    act::with(|s| {
        let values: Vec<(i32, f64)> = (first..=today).map(|d| (d, s.seconds(d))).collect();
        let mut ranked: Vec<&(i32, f64)> = values.iter().filter(|v| v.1 > 0.0).collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
        let peaks: Vec<i32> = ranked.iter().take(3).map(|v| v.0).collect();

        let mut hovered = None;
        w::card_with(
            ui,
            &t,
            "Activity",
            Some("Screen time per day - last 12 months"),
            false,
            |ui| {
                w::tag(ui, &t, "KOMTRZ", Tone::Neutral, None);
            },
            |ui| {
                ui.add_space(2.0);
                hovered = heatmap(ui, &t, s, first, today, &peaks, &mut selected);
                ui.add_space(6.0);
                legend(ui, &t, s, hovered.unwrap_or(selected));
            },
        );
        stats(ui, &t, s, &values, today);
        two_columns(ui, |i, ui| match i {
            0 => hour_panel(ui, &t, s, selected),
            _ => apps_panel(ui, &t, s, selected),
        });
    });
    *SELECTED.lock() = Some(selected);
}

fn level(s: f64) -> usize {
    match s {
        s if s < 60.0 => 0,
        s if s < 3600.0 => 1,
        s if s < 3.0 * 3600.0 => 2,
        s if s < 6.0 * 3600.0 => 3,
        _ => 4,
    }
}

fn level_color(t: &Theme, l: usize) -> Color32 {
    match l {
        0 => alpha(t.ink_ghost, 0.55),
        1 => alpha(t.ink, 0.22),
        2 => alpha(t.ink, 0.42),
        3 => alpha(t.ink, 0.66),
        _ => alpha(t.ink, 0.92),
    }
}

fn month_label(i: i32, first: i32) -> Option<&'static str> {
    let col = |i: i32| (0..7).map(move |d| civil_from_days(first + i * 7 + d));
    if let Some((_, m, _)) = col(i).find(|x| x.2 == 1) {
        return Some(MONTHS[m as usize - 1]);
    }
    if i != 0 {
        return None;
    }
    let next = (0..WEEKS).find(|&j| col(j).any(|x| x.2 == 1)).unwrap_or(WEEKS);
    (next >= 3).then(|| MONTHS[civil_from_days(first).1 as usize - 1])
}

fn heatmap(ui: &mut Ui, t: &Theme, s: &Store, first: i32, today: i32, peaks: &[i32], selected: &mut i32) -> Option<i32> {
    let width = ui.available_width();
    let cell = ((width - LABEL_W - GAP * (WEEKS - 1) as f32) / WEEKS as f32).floor().clamp(8.0, 22.0);
    let height = MONTH_H + cell * 7.0 + GAP * 6.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let p = ui.painter();
    let origin = pos2(rect.left() + LABEL_W, rect.top() + MONTH_H);
    let step = cell + GAP;

    for i in 0..WEEKS {
        if let Some(label) = month_label(i, first) {
            p.text(pos2(origin.x + i as f32 * step, rect.top()), Align2::LEFT_TOP, label, theme::body(12.0), t.ink_soft);
        }
    }
    for (r, d) in WEEKDAYS.iter().enumerate() {
        p.text(pos2(rect.left(), origin.y + r as f32 * step + cell / 2.0), Align2::LEFT_CENTER, *d, theme::body(12.0), t.ink_soft);
    }

    let hovered = resp.hover_pos().and_then(|pos| {
        let (x, y) = (pos.x - origin.x, pos.y - origin.y);
        if x < 0.0 || y < 0.0 || x % step > cell || y % step > cell {
            return None;
        }
        let (col, row) = ((x / step) as i32, (y / step) as i32);
        let d = first + col * 7 + row;
        (col < WEEKS && row < 7 && d <= today).then_some(d)
    });

    let radius = (cell * 0.18).max(2.0);
    for i in 0..WEEKS {
        for r in 0..7 {
            let d = first + i * 7 + r;
            if d > today {
                continue;
            }
            let cr = Rect::from_min_size(pos2(origin.x + i as f32 * step, origin.y + r as f32 * step), vec2(cell, cell));
            let fill = if peaks.contains(&d) { PEAK } else { level_color(t, level(s.seconds(d))) };
            p.rect_filled(cr, radius, fill);
            if d == *selected || d == today {
                let c = if d == *selected { t.accent } else { t.ink_soft };
                p.rect_stroke(cr, radius, Stroke::new(1.5, c), StrokeKind::Inside);
            }
        }
    }

    if let Some(d) = hovered {
        let secs = s.seconds(d);
        let tip = format!("{} - {}", date_text(d), if secs > 0.0 { duration(secs) } else { "No activity".into() });
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text_at_pointer(tip);
        if resp.clicked() {
            *selected = d;
        }
    }
    hovered
}

fn legend(ui: &mut Ui, t: &Theme, s: &Store, focus: i32) {
    let secs = s.seconds(focus);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        w::text(ui, date_text(focus), theme::medium(12.0), t.ink);
        w::text(ui, if secs > 0.0 { duration(secs) } else { "No activity".into() }, theme::mono(11.0), t.ink_soft);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let swatch = |ui: &mut Ui, c: Color32| {
                let (r, _) = ui.allocate_exact_size(vec2(11.0, 11.0), Sense::hover());
                ui.painter().rect_filled(r, 2.5, c);
            };
            w::text(ui, "Top days", theme::body(12.0), t.ink_faint);
            swatch(ui, PEAK);
            ui.add_space(10.0);
            w::text(ui, "More", theme::body(12.0), t.ink_faint);
            for l in (0..5).rev() {
                swatch(ui, level_color(t, l));
            }
            w::text(ui, "Less", theme::body(12.0), t.ink_faint);
        });
    });
}

fn panel(ui: &mut Ui, t: &Theme, width: f32, pad: f32, content: impl FnOnce(&mut Ui)) {
    Frame::new().fill(t.panel).corner_radius(RADIUS).inner_margin(Margin::same(pad as i8)).show(ui, |ui| {
        ui.set_width(width - pad * 2.0);
        ui.vertical(content);
    });
}

fn stats(ui: &mut Ui, t: &Theme, s: &Store, values: &[(i32, f64)], today: i32) {
    let now = s.seconds(today);
    let recent: Vec<f64> = values.iter().filter(|v| v.0 >= today - 30 && v.1 > 0.0).map(|v| v.1).collect();
    let average = if recent.is_empty() { 0.0 } else { recent.iter().sum::<f64>() / recent.len() as f64 };
    let week_start = today - weekday(today) as i32;
    let week: f64 = values.iter().filter(|v| v.0 >= week_start).map(|v| v.1).sum();
    let best = values.iter().copied().fold(None::<(i32, f64)>, |b, v| match b {
        Some(x) if x.1 >= v.1 => Some(x),
        _ => Some(v),
    });
    let active = values.iter().filter(|v| v.1 > 0.0).count();
    let max_day = values.iter().map(|v| v.1).fold(1.0, f64::max);
    let best_s = best.map(|b| b.1).unwrap_or(0.0);

    let today_caption = if average > 0.0 {
        format!("{}{} vs daily average", if now >= average { "+" } else { "-" }, duration((now - average).abs()))
    } else {
        "Tracking since today".into()
    };
    let best_caption = match best {
        Some((d, v)) if v > 0.0 => date_text(d),
        Some(_) => "No activity yet".into(),
        None => String::new(),
    };
    let items = [
        ("Today", now, today_caption, now / max_day, false),
        ("Daily average", average, "Last 30 days".to_string(), average / max_day, false),
        ("This week", week, format!("{active} active days in 12 months"), week / (7.0 * max_day), false),
        ("Best day", best_s, best_caption, if best_s > 0.0 { 1.0 } else { 0.0 }, true),
    ];
    let gap = w::GAP;
    let cw = (ui.available_width() - gap * 3.0) / 4.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (label, secs, caption, fraction, peak) in items {
            panel(ui, t, cw, 16.0, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                w::mono_label(ui, label, t.ink_faint);
                w::text(ui, if secs > 0.0 { duration(secs) } else { "0m".into() }, theme::light(28.0), t.ink);
                w::segmented_ticks(ui, t, &[(fraction.clamp(0.0, 1.0), if peak { PEAK } else { t.primary })], 24, 14.0);
                w::text(ui, caption, theme::body(12.0), t.ink_faint);
            });
        }
    });
}

fn two_columns(ui: &mut Ui, mut add: impl FnMut(usize, &mut Ui)) {
    let gap = w::GAP;
    let cw = (ui.available_width() - gap) / 2.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for i in 0..2 {
            ui.allocate_ui_with_layout(vec2(cw, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(cw);
                add(i, ui)
            });
        }
    });
}

fn hour_panel(ui: &mut Ui, t: &Theme, s: &Store, selected: i32) {
    let zero = [0.0; 24];
    let hours = s.day(selected).map(|d| d.hours.as_slice()).filter(|h| h.len() >= 24).unwrap_or(&zero);
    let top = hours.iter().copied().fold(600.0, f64::max);
    w::card(ui, t, "By hour", Some(&date_text(selected)), false, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.add_space(2.0);
        let width = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(vec2(width, 120.0), Sense::hover());
        let bw = (width - GAP * 23.0) / 24.0;
        let p = ui.painter();
        let mut tip = None;
        for (h, &v) in hours.iter().take(24).enumerate() {
            let bh = (120.0 * v / top).max(3.0) as f32;
            let x = rect.left() + h as f32 * (bw + GAP);
            let r = Rect::from_min_max(pos2(x, rect.bottom() - bh), pos2(x + bw, rect.bottom()));
            let fill = if v > 0.0 { alpha(t.primary, (0.35 + 0.6 * v / top) as f32) } else { alpha(t.ink_ghost, 0.5) };
            p.rect_filled(r, 2.0, fill);
            if resp.hover_pos().is_some_and(|pos| pos.x >= x && pos.x < x + bw + GAP) {
                tip = Some(format!("{h}:00 - {}", duration(v)));
            }
        }
        if let Some(tip) = tip {
            resp.on_hover_text_at_pointer(tip);
        }
        let labels = ["00:00", "06:00", "12:00", "18:00", "24:00"];
        let galleys: Vec<_> = labels.iter().map(|l| ui.painter().layout_no_wrap(l.to_string(), theme::mono(11.0), t.ink_faint)).collect();
        let lh = galleys.iter().map(|g| g.size().y).fold(0.0, f32::max);
        let (axis, _) = ui.allocate_exact_size(vec2(width, lh), Sense::hover());
        let spacer = (width - galleys.iter().map(|g| g.size().x).sum::<f32>()) / 4.0;
        let mut x = axis.left();
        for g in galleys {
            let gw = g.size().x;
            ui.painter().galley(pos2(x, axis.top()), g, t.ink_faint);
            x += gw + spacer;
        }
    });
}

fn apps_panel(ui: &mut Ui, t: &Theme, s: &Store, selected: i32) {
    let mut apps: Vec<(&String, f64)> = s.day(selected).map(|d| d.apps.iter().map(|(k, v)| (k, *v)).collect()).unwrap_or_default();
    let count = apps.len();
    apps.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    apps.truncate(8);
    let top = apps.first().map(|a| a.1).unwrap_or(1.0).max(1.0);
    w::card(ui, t, "Apps", Some(&format!("{count} apps used")), false, |ui| {
        ui.add_space(2.0);
        if apps.is_empty() {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 120.0), Sense::hover());
            ui.painter().text(r.center(), Align2::CENTER_CENTER, "No app activity recorded for this day.", theme::body(12.0), t.ink_faint);
            return;
        }
        ui.spacing_mut().item_spacing.y = 8.0;
        for (id, secs) in apps {
            let name = s.name(id);
            let width = ui.available_width();
            let (row, _) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(row.min, vec2(20.0, 20.0))));
            w::avatar(&mut child, t, &name, id, 20.0);
            let name_rect = Rect::from_min_size(pos2(row.left() + 30.0, row.top()), vec2(150.0, 20.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(name_rect).layout(Layout::left_to_right(Align::Center)));
            w::text(&mut child, &name, theme::body(13.0), t.ink).on_hover_text(id);
            let bar_l = name_rect.right() + 10.0;
            let bar_r = row.right() - 74.0;
            if bar_r > bar_l {
                let bar = Rect::from_min_max(pos2(bar_l, row.center().y - 3.0), pos2(bar_r, row.center().y + 3.0));
                let p = ui.painter();
                p.rect_filled(bar, 3.0, alpha(t.ink_ghost, 0.5));
                let fw = (bar.width() * (secs / top) as f32).max(4.0);
                p.rect_filled(Rect::from_min_size(bar.min, vec2(fw, 6.0)), 3.0, alpha(t.primary, 0.8));
            }
            ui.painter().text(pos2(row.right(), row.center().y), Align2::RIGHT_CENTER, duration(secs), theme::mono(11.0), t.ink_soft);
        }
    });
}
