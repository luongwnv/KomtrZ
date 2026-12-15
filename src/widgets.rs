use crate::data::FormFactor;
use crate::fmt;
use crate::icons::Icon;
use crate::theme::{self, RADIUS, Theme, alpha};
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Mesh, Pos2, Rect, Response, RichText, Sense, Shape, Stroke,
    Ui, Vec2, pos2, vec2,
};

pub const GAP: f32 = 14.0;

// ---------- text ----------

pub fn mono_label(ui: &mut Ui, text: &str, color: Color32) -> Response {
    ui.add(egui::Label::new(RichText::new(text.to_uppercase()).font(theme::medium(11.0)).color(color).extra_letter_spacing(0.4)).truncate())
}

pub fn text(ui: &mut Ui, s: impl Into<String>, font: egui::FontId, color: Color32) -> Response {
    ui.add(egui::Label::new(RichText::new(s.into()).font(font).color(color)).truncate())
}

pub fn value_unit(ui: &mut Ui, t: &Theme, value: &str, unit: &str, size: f32, color: Color32) {
    value_unit_with(ui, value, unit, theme::light(size), theme::body((size * 0.42).max(11.0)), 3.0, color, t.ink_faint);
}

#[allow(clippy::too_many_arguments)]
pub fn value_unit_with(
    ui: &mut Ui,
    value: &str,
    unit: &str,
    value_font: egui::FontId,
    unit_font: egui::FontId,
    gap: f32,
    color: Color32,
    unit_color: Color32,
) {
    let vg = ui.painter().layout_no_wrap(value.to_string(), value_font, color);
    let ug = (!unit.is_empty()).then(|| ui.painter().layout_no_wrap(unit.to_string(), unit_font, unit_color));
    let base = |g: &egui::Galley| g.rows.first().and_then(|r| r.row.glyphs.first()).map(|gl| gl.pos.y).unwrap_or(g.size().y);
    let bv = base(&vg);
    let uw = ug.as_ref().map(|g| gap + g.size().x).unwrap_or(0.0);
    let (r, _) = ui.allocate_exact_size(vec2(vg.size().x + uw, vg.size().y), Sense::hover());
    let p = ui.painter();
    if let Some(g) = ug {
        let pos = pos2(r.left() + vg.size().x + gap, r.top() + bv - base(&g));
        p.galley(pos, g, unit_color);
    }
    p.galley(r.min, vg, color);
}

pub fn big_value(ui: &mut Ui, t: &Theme, main: &str, tail: &str, size: f32) {
    let mut job = egui::text::LayoutJob::default();
    let fmt =
        |c: Color32| egui::TextFormat { font_id: theme::light(size), color: c, extra_letter_spacing: -size * 0.025, ..Default::default() };
    job.append(main, 0.0, fmt(t.ink));
    job.append(tail, 0.0, fmt(t.ink_faint));
    ui.label(job);
}

pub fn stat_cell(ui: &mut Ui, t: &Theme, label: &str, value: &str, unit: &str, size: f32) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        text(ui, label, theme::body(12.0), t.ink_soft);
        value_unit(ui, t, value, unit, size, t.primary);
    });
}

pub fn legend_dot(ui: &mut Ui, t: &Theme, color: Color32, label: &str, value: Option<&str>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (r, _) = ui.allocate_exact_size(vec2(7.0, 14.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 3.5, color);
        text(ui, label, theme::body(12.0), t.ink_soft);
        if let Some(v) = value {
            text(ui, v, theme::mono(12.0), t.ink);
        }
    });
}

pub fn key_value(ui: &mut Ui, t: &Theme, key: &str, value: &str) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 32.0), Sense::hover());
    let p = ui.painter();
    p.text(pos2(rect.left(), rect.center().y), Align2::LEFT_CENTER, key, theme::body(12.0), t.ink_soft);
    let g = p.layout_no_wrap(value.to_string(), theme::mono(12.0), t.ink);
    let max = (w * 0.62).max(80.0);
    let galley = if g.size().x > max {
        let mut v = value.to_string();
        while v.chars().count() > 4 && p.layout_no_wrap(format!("{v}..."), theme::mono(12.0), t.ink).size().x > max {
            v.remove(0);
        }
        p.layout_no_wrap(format!("...{v}"), theme::mono(12.0), t.ink)
    } else {
        g
    };
    p.galley(pos2(rect.right() - galley.size().x, rect.center().y - galley.size().y / 2.0), galley, t.ink);
    p.line_segment([pos2(rect.left(), rect.bottom()), pos2(rect.right(), rect.bottom())], Stroke::new(1.0, t.line_soft));
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Neutral,
    Good,
    Warn,
    Bad,
    Dark,
}

pub fn tag(ui: &mut Ui, t: &Theme, label: &str, tone: Tone, width: Option<f32>) -> Response {
    let (fg, bg) = match tone {
        Tone::Neutral => (t.ink_soft, t.well),
        Tone::Good => (t.accent_deep, alpha(t.accent, 0.16)),
        Tone::Warn => (theme::hex(0xB56F00), alpha(t.warn, 0.2)),
        Tone::Bad => (t.danger, alpha(t.danger, 0.14)),
        Tone::Dark => (t.inverse, t.selected),
    };
    let g = ui.painter().layout_no_wrap(label.to_string(), theme::mono(11.0), fg);
    let w = width.unwrap_or(g.size().x + 12.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
    ui.painter().rect_filled(rect, 4.0, bg);
    ui.painter().galley(rect.center() - g.size() / 2.0, g, fg);
    resp
}

// ---------- surfaces ----------

pub fn card<R>(ui: &mut Ui, t: &Theme, title: &str, subtitle: Option<&str>, fill_height: bool, content: impl FnOnce(&mut Ui) -> R) -> R {
    card_with(ui, t, title, subtitle, fill_height, |_| {}, content)
}

pub fn card_with<R>(
    ui: &mut Ui,
    t: &Theme,
    title: &str,
    subtitle: Option<&str>,
    fill_height: bool,
    trailing: impl FnOnce(&mut Ui),
    content: impl FnOnce(&mut Ui) -> R,
) -> R {
    card_padded(ui, t, 18.0, title, subtitle, fill_height, trailing, content)
}

#[allow(clippy::too_many_arguments)]
pub fn card_padded<R>(
    ui: &mut Ui,
    t: &Theme,
    pad: f32,
    title: &str,
    subtitle: Option<&str>,
    fill_height: bool,
    trailing: impl FnOnce(&mut Ui),
    content: impl FnOnce(&mut Ui) -> R,
) -> R {
    let outer_h = ui.available_height();
    let outer_w = ui.available_width();
    Frame::new()
        .fill(t.panel)
        .corner_radius(RADIUS)
        .inner_margin(Margin::same(pad as i8))
        .show(ui, |ui| {
            ui.set_width(outer_w - pad * 2.0);
            if fill_height {
                ui.set_min_height((outer_h - pad * 2.0).max(0.0));
            }
            ui.spacing_mut().item_spacing.y = 14.0;
            if !title.is_empty() || subtitle.is_some() {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.set_max_width(outer_w - pad * 2.0 - 60.0);
                        if !title.is_empty() {
                            mono_label(ui, title, t.ink_soft);
                        }
                        if let Some(s) = subtitle {
                            text(ui, s, theme::body(12.0), t.ink_faint);
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Min), trailing);
                });
            }
            content(ui)
        })
        .inner
}

pub fn row(ui: &mut Ui, height: f32, weights: &[f32], mut add: impl FnMut(usize, &mut Ui)) {
    let n = weights.len();
    let w = ui.available_width();
    let total: f32 = weights.iter().sum();
    let stacked = n > 1 && (w - GAP * (n as f32 - 1.0)) / (n as f32) < 300.0;
    if stacked {
        for i in 0..n {
            ui.allocate_ui_with_layout(vec2(w, height), Layout::top_down(Align::Min), |ui| {
                ui.set_width(w);
                add(i, ui)
            });
            if i + 1 < n {
                ui.add_space(GAP);
            }
        }
        return;
    }
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        for (i, wt) in weights.iter().enumerate() {
            let cw = (w - GAP * (n as f32 - 1.0)) * wt / total;
            ui.allocate_ui_with_layout(vec2(cw, height), Layout::top_down(Align::Min), |ui| {
                ui.set_width(cw);
                ui.set_height(height);
                add(i, ui)
            });
        }
    });
}

pub fn divider(ui: &mut Ui, t: &Theme) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, t.line_soft);
}

// ---------- controls ----------

fn hovered_fill(resp: &Response, base: Color32, hover: Color32) -> Color32 {
    if resp.hovered() { hover } else { base }
}

pub fn icon_glyph(painter: &egui::Painter, center: Pos2, icon: Icon, size: f32, color: Color32) {
    if matches!(icon, Icon::SidebarRight) {
        let r = Rect::from_center_size(center, vec2(size * 1.05, size * 0.84));
        let stroke = Stroke::new((size * 0.09).max(1.0), color);
        painter.rect_stroke(r, size * 0.16, stroke, egui::StrokeKind::Middle);
        let x = r.right() - r.width() * 0.34;
        painter.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], stroke);
        return;
    }
    if matches!(icon, Icon::StorageMap) {
        let (ring, dot) = (size * 0.31, size * 0.13);
        let stroke = Stroke::new((size * 0.075).max(1.0), color);
        painter.circle_stroke(center, dot, stroke);
        for i in 0..6 {
            let a = std::f32::consts::FRAC_PI_6 + i as f32 * std::f32::consts::FRAC_PI_3;
            painter.circle_stroke(center + vec2(a.cos(), a.sin()) * ring, dot, stroke);
        }
        return;
    }
    painter.text(
        center,
        Align2::CENTER_CENTER,
        icon.glyph(),
        if icon.filled() { theme::icon_fill(size) } else { theme::icon(size) },
        color,
    );
}

pub fn square_button(ui: &mut Ui, t: &Theme, icon: Icon, size: f32, active: bool, bare: bool, tip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let fill = if active {
        t.selected
    } else if bare {
        hovered_fill(&resp, Color32::TRANSPARENT, alpha(t.ink_ghost, 0.45))
    } else {
        hovered_fill(&resp, t.raised, alpha(t.raised, 0.7))
    };
    ui.painter().rect_filled(rect, size * 0.3, fill);
    let fg = if active {
        t.inverse
    } else if bare && !resp.hovered() {
        t.ink_soft
    } else {
        t.ink
    };
    icon_glyph(ui.painter(), rect.center(), icon, size * if bare { 0.57 } else { 0.5 }, fg);
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if tip.is_empty() { resp } else { resp.on_hover_text(tip) }
}

pub fn circle_button(ui: &mut Ui, t: &Theme, icon: Icon, size: f32, tip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let fill = hovered_fill(&resp, t.well, alpha(t.ink_ghost, 0.8));
    ui.painter().circle_filled(rect.center(), size / 2.0, fill);
    icon_glyph(ui.painter(), rect.center(), icon, size * 0.44, t.ink);
    resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip)
}

pub fn pill_button(ui: &mut Ui, t: &Theme, label: &str, icon: Option<Icon>, prominent: bool, destructive: bool, enabled: bool) -> Response {
    let font = theme::medium(12.0);
    let g = ui.painter().layout_no_wrap(label.to_string(), font, t.ink);
    let icon_w = if icon.is_some() { 20.0 } else { 0.0 };
    let size = vec2(g.size().x + icon_w + 28.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    let (fg, bg) = if prominent {
        (t.inverse, if destructive { t.danger } else { t.selected })
    } else {
        (if destructive { t.danger } else { t.ink }, t.raised)
    };
    let dim = if !enabled {
        0.45
    } else if resp.hovered() {
        0.85
    } else {
        1.0
    };
    p.rect_filled(rect, 15.0, alpha(bg, dim));
    if !prominent {
        p.rect_stroke(rect, 15.0, Stroke::new(1.0, alpha(t.line, dim)), egui::StrokeKind::Inside);
    }
    let mut x = rect.left() + 14.0;
    if let Some(i) = icon {
        icon_glyph(p, pos2(x + 7.0, rect.center().y), i, 14.0, alpha(fg, dim));
        x += icon_w;
    }
    p.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, label, theme::medium(12.0), alpha(fg, dim));
    if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
}

pub fn pill_picker<V: PartialEq + Copy>(ui: &mut Ui, t: &Theme, value: &mut V, options: &[(V, &str)], compact: bool) -> bool {
    let (fs, h, padx) = if compact { (12.5, 28.0, 14.0) } else { (13.5, 32.0, 18.0) };
    let widths: Vec<f32> =
        options.iter().map(|(_, l)| ui.painter().layout_no_wrap(l.to_string(), theme::medium(fs), t.ink).size().x + padx * 2.0).collect();
    let total = widths.iter().sum::<f32>() + 2.0 * (options.len() as f32 - 1.0) + 6.0;
    let (rect, _) = ui.allocate_exact_size(vec2(total, h + 6.0), Sense::hover());
    ui.painter().rect_filled(rect, (h + 6.0) / 2.0, t.well);
    let mut x = rect.left() + 3.0;
    let mut changed = false;
    for (i, (v, label)) in options.iter().enumerate() {
        let r = Rect::from_min_size(pos2(x, rect.top() + 3.0), vec2(widths[i], h));
        let id = ui.scope_id().with(("pill", rect.left() as i32, rect.top() as i32, i));
        let resp = ui.interact(r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let on = *v == *value;
        if on {
            ui.painter().rect_filled(r.translate(vec2(0.0, 1.0)), h / 2.0, alpha(Color32::BLACK, 0.06));
            ui.painter().rect_filled(r, h / 2.0, t.pill_on);
        } else if resp.hovered() {
            ui.painter().rect_filled(r, h / 2.0, alpha(t.ink_ghost, 0.35));
        }
        let font = if on { theme::medium(fs) } else { theme::body(fs) };
        ui.painter().text(r.center(), Align2::CENTER_CENTER, *label, font, if on { t.ink } else { t.ink_soft });
        if resp.clicked() && !on {
            *value = *v;
            changed = true;
        }
        x += widths[i] + 2.0;
    }
    changed
}

pub fn toggle(ui: &mut Ui, t: &Theme, on: &mut bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(40.0, 22.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let k = ui.ctx().animate_bool(resp.id, *on);
    let p = ui.painter();
    p.rect_filled(rect, 11.0, if *on { t.accent } else { t.ink_ghost });
    let x = egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, k);
    p.circle_filled(pos2(x, rect.center().y), 8.5, Color32::WHITE);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

pub fn search_field(ui: &mut Ui, t: &Theme, value: &mut String, hint: &str, width: f32) -> Response {
    let id = ui.scope_id().with(("search-focus", hint));
    let focused = ui.ctx().data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let out = Frame::new()
        .fill(t.raised)
        .corner_radius(10.0)
        .stroke(Stroke::new(1.0, if focused { t.ink_ghost } else { Color32::TRANSPARENT }))
        .inner_margin(Margin::symmetric(12, 0))
        .show(ui, |ui| {
            ui.set_height(32.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (r, _) = ui.allocate_exact_size(vec2(14.0, 20.0), Sense::hover());
                icon_glyph(ui.painter(), r.center(), Icon::Search, 13.0, t.ink_faint);
                let clear = if value.is_empty() { 0.0 } else { 22.0 };
                let resp = ui.add(
                    egui::TextEdit::singleline(value)
                        .hint_text(RichText::new(hint).color(t.ink_faint))
                        .font(theme::body(12.0))
                        .frame(egui::Frame::NONE)
                        .margin(Margin::ZERO)
                        .desired_width(width - 46.0 - clear),
                );
                if !value.is_empty() {
                    let (cr, cresp) = ui.allocate_exact_size(vec2(14.0, 20.0), Sense::click());
                    ui.painter().circle_filled(cr.center(), 6.5, t.ink_faint);
                    icon_glyph(ui.painter(), cr.center(), Icon::Close, 8.0, t.raised);
                    if cresp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        value.clear();
                    }
                }
                resp
            })
            .inner
        })
        .inner;
    let has_focus = out.has_focus();
    ui.ctx().data_mut(|d| d.insert_temp(id, has_focus));
    out
}

pub fn hero_chip(ui: &mut Ui, t: &Theme, icon: Option<Icon>, label: &str) {
    hero_chip_sized(ui, t, icon, label, false)
}

pub fn hero_chip_sized(ui: &mut Ui, t: &Theme, icon: Option<Icon>, label: &str, compact: bool) {
    let g = ui.painter().layout_no_wrap(label.to_string(), theme::mono(12.0), t.ink_soft);
    let icon_w = if icon.is_some() { 13.0 + 6.0 } else { 0.0 };
    let (pad, h, rad) = if compact { (10.0, 28.0, 8.0) } else { (12.0, 34.0, 10.0) };
    let (r, _) = ui.allocate_exact_size(vec2(pad * 2.0 + icon_w + g.size().x, h), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, rad, t.raised);
    let mut x = r.left() + pad;
    if let Some(i) = icon {
        icon_glyph(p, pos2(x + 6.5, r.center().y), i, 13.0, t.ink_soft);
        x += icon_w;
    }
    p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, t.ink_soft);
}

pub fn empty_state(ui: &mut Ui, t: &Theme, icon: Icon, title: &str, detail: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(18.0);
        let (r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
        icon_glyph(ui.painter(), r.center(), icon, 22.0, t.ink_faint);
        text(ui, title, theme::medium(13.0), t.ink_soft);
        if !detail.is_empty() {
            text(ui, detail, theme::body(12.0), t.ink_faint);
        }
        ui.add_space(18.0);
    });
}

pub fn avatar(ui: &mut Ui, t: &Theme, name: &str, exe: &str, size: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if let Some(tex) = crate::appicon::texture(ui.ctx(), exe) {
        egui::Image::new((tex.id(), r.size())).paint_at(ui, r);
        return;
    }
    let h = name.bytes().fold(5381u32, |a, b| a.wrapping_mul(33) ^ b as u32);
    let palette = [0x2F6FD6, 0xEFA15A, 0x2FA58C, 0x8B6CF2, 0xE66AA6, 0x4CCB6E, 0xC9A227, 0x7A7A82];
    let c = theme::hex(palette[(h % palette.len() as u32) as usize]);
    ui.painter().rect_filled(r, size * 0.28, alpha(c, if t.dark { 0.32 } else { 0.18 }));
    let letter: String = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        letter,
        theme::semibold(size * 0.48),
        if t.dark { theme::hex(0xF3F3F4) } else { c },
    );
}

pub fn capsule_bar(ui: &mut Ui, t: &Theme, fraction: f64, color: Color32, height: f32) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    ui.painter().rect_filled(r, height / 2.0, alpha(t.ink_ghost, 0.5));
    let fw = (w * fraction.clamp(0.0, 1.0) as f32).max(height.min(3.0));
    ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(fw, height)), height / 2.0, color);
}

// ---------- charts ----------

fn tooltip(painter: &egui::Painter, t: &Theme, center: Pos2, lines: &[String], bounds: Rect) {
    let font = egui::FontId::new(10.5, egui::FontFamily::Monospace);
    let galleys: Vec<_> = lines.iter().map(|l| painter.layout_no_wrap(l.clone(), font.clone(), t.inverse)).collect();
    let w = galleys.iter().map(|g| g.size().x).fold(0.0, f32::max) + 16.0;
    let h = galleys.iter().map(|g| g.size().y).sum::<f32>() + 8.0 + 2.0 * (galleys.len() as f32 - 1.0);
    let x = center.x.clamp(bounds.left() + w / 2.0, bounds.right() - w / 2.0);
    let y = center.y.clamp(bounds.top() + h / 2.0, bounds.bottom() - h / 2.0);
    let r = Rect::from_center_size(pos2(x, y), vec2(w, h.max(22.0)));
    painter.rect_filled(r, 6.0, t.selected);
    let mut ty = r.top() + (r.height() - (h - 8.0)) / 2.0;
    for g in galleys {
        let gh = g.size().y;
        painter.galley(pos2(r.left() + 8.0, ty), g, t.inverse);
        ty += gh + 2.0;
    }
}

fn ghost(t: &Theme) -> Color32 {
    alpha(t.ink_ghost, 0.55)
}

pub fn tick_meter(ui: &mut Ui, t: &Theme, fraction: f64, ticks: usize, color: Color32, height: f32) {
    segmented_ticks(ui, t, &[(fraction, color)], ticks, height);
}

pub fn segmented_ticks(ui: &mut Ui, t: &Theme, segments: &[(f64, Color32)], ticks: usize, height: f32) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    let gap = 3.0;
    let tw = ((w - gap * (ticks as f32 - 1.0)) / ticks as f32).max(1.0);
    let mut colors = vec![];
    let mut acc = 0.0;
    for (f, c) in segments {
        let start = (acc * ticks as f64).round() as usize;
        acc += f.max(0.0);
        let end = ((acc * ticks as f64).round() as usize).min(ticks);
        if end > start {
            colors.extend(std::iter::repeat_n(*c, end - start));
        }
    }
    let p = ui.painter();
    for i in 0..ticks {
        let r = Rect::from_min_size(pos2(rect.left() + i as f32 * (tw + gap), rect.top()), vec2(tw, height));
        p.rect_filled(r, (tw / 2.0).min(2.0), colors.get(i).copied().unwrap_or(ghost(t)));
    }
}

pub fn mirror_bars(
    ui: &mut Ui,
    t: &Theme,
    up: &[f64],
    down: &[f64],
    up_color: Color32,
    down_color: Color32,
    height: f32,
    labels: (&str, &str),
) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    let n = up.len().max(1);
    let step = w / n as f32;
    let top = up.iter().chain(down.iter()).copied().fold(1.0, f64::max);
    let mid = rect.center().y;
    let hover = resp.hover_pos().map(|p| (((p.x - rect.left()) / step) as usize).min(n - 1));
    let p = ui.painter();
    p.rect_filled(Rect::from_min_size(pos2(rect.left(), mid - 0.5), vec2(w, 1.0)), 0.0, t.line);
    let bw = 2.0;
    let half = height / 2.0 - 4.0;
    for i in 0..n {
        let x = rect.left() + i as f32 * step + (step - bw) / 2.0;
        let dim = hover.is_some_and(|h| h != i);
        if let Some(v) = up.get(i) {
            let h = ((v / top).sqrt() as f32 * half).max(1.0);
            p.rect_filled(
                Rect::from_min_size(pos2(x, mid - 2.0 - h), vec2(bw, h)),
                bw / 2.0,
                alpha(up_color, if dim { 0.45 } else { 1.0 }),
            );
        }
        if let Some(v) = down.get(i) {
            let h = ((v / top).sqrt() as f32 * half).max(1.0);
            p.rect_filled(Rect::from_min_size(pos2(x, mid + 2.0), vec2(bw, h)), bw / 2.0, alpha(down_color, if dim { 0.45 } else { 1.0 }));
        }
    }
    if let Some(i) = hover.filter(|i| *i < up.len() && *i < down.len()) {
        let lines = [format!("{} {}", labels.0, fmt::rate(up[i])), format!("{} {}", labels.1, fmt::rate(down[i]))];
        tooltip(p, t, pos2(rect.left() + (i as f32 + 0.5) * step, rect.top() + 22.0), &lines, rect);
    }
}

fn smooth(points: &[Pos2]) -> Vec<Pos2> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(points.len() * 6);
    out.push(points[0]);
    for i in 1..points.len() {
        let p0 = points[i.saturating_sub(2)];
        let p1 = points[i - 1];
        let p2 = points[i];
        let p3 = points[(i + 1).min(points.len() - 1)];
        let c1 = p1 + (p2 - p0) / 6.0;
        let c2 = p2 - (p3 - p1) / 6.0;
        for s in 1..=6 {
            let u = s as f32 / 6.0;
            let a = 1.0 - u;
            let pt = p1.to_vec2() * a * a * a + c1.to_vec2() * 3.0 * a * a * u + c2.to_vec2() * 3.0 * a * u * u + p2.to_vec2() * u * u * u;
            out.push(pt.to_pos2());
        }
    }
    out
}

pub struct Series<'a> {
    pub values: &'a [f64],
    pub color: Color32,
    pub fill: f32,
}

pub fn area_chart(ui: &mut Ui, t: &Theme, series: &[Series], max: f64, height: f32, format: &dyn Fn(f64) -> String) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    let p = ui.painter();
    for f in [0.25, 0.5, 0.75] {
        let y = rect.top() + height * f;
        let mut x = rect.left();
        while x < rect.right() {
            p.line_segment([pos2(x, y), pos2((x + 2.0).min(rect.right()), y)], Stroke::new(1.0, t.line_soft));
            x += 6.0;
        }
    }
    let top = max.max(1e-4);
    let pts_of = |vals: &[f64]| -> Vec<Pos2> {
        let n = (vals.len().max(2) - 1) as f32;
        vals.iter()
            .enumerate()
            .map(|(i, v)| pos2(rect.left() + w * i as f32 / n, rect.bottom() - 4.0 - (v / top).clamp(0.0, 1.0) as f32 * (height - 8.0)))
            .collect()
    };
    for s in series {
        if s.values.len() < 2 {
            continue;
        }
        let line = smooth(&pts_of(s.values));
        let mut mesh = Mesh::default();
        let top_c = alpha(s.color, s.fill * 1.6);
        for (i, pt) in line.iter().enumerate() {
            let k = 1.0 - (pt.y - rect.top()) / height;
            mesh.colored_vertex(*pt, alpha(top_c, 0.4 + 0.6 * k));
            mesh.colored_vertex(pos2(pt.x, rect.bottom()), Color32::TRANSPARENT);
            if i > 0 {
                let b = (i as u32) * 2;
                mesh.add_triangle(b - 2, b - 1, b);
                mesh.add_triangle(b - 1, b, b + 1);
            }
        }
        p.add(Shape::mesh(mesh));
        p.add(Shape::line(line, Stroke::new(1.6, s.color)));
    }
    if let (Some(pos), Some(first)) = (resp.hover_pos(), series.first()) {
        let n = first.values.len().max(2) - 1;
        let i = (((pos.x - rect.left()) / w * n as f32).round() as usize).min(first.values.len().saturating_sub(1));
        let pts = pts_of(first.values);
        if let Some(pt) = pts.get(i) {
            let mut y = rect.top();
            while y < rect.bottom() {
                p.line_segment([pos2(pt.x, y), pos2(pt.x, (y + 3.0).min(rect.bottom()))], Stroke::new(1.0, t.ink_faint));
                y += 6.0;
            }
            p.circle_filled(*pt, 4.5, t.raised);
            p.circle_stroke(*pt, 4.5, Stroke::new(2.0, first.color));
            tooltip(p, t, pos2(pt.x, (pt.y - 18.0).max(rect.top() + 12.0)), &[format(first.values[i])], rect);
        }
    }
}

pub fn semi_gauge(painter: &egui::Painter, t: &Theme, rect: Rect, segments: &[(f64, Color32)], width: f32) {
    let r = (rect.width() / 2.0).min(rect.height()) - width / 2.0;
    let c = pos2(rect.center().x, rect.top() + r + width / 2.0);
    let arc = |from: f64, to: f64, color: Color32| {
        let steps = ((to - from) * 80.0).ceil().max(2.0) as usize;
        let pts: Vec<Pos2> = (0..=steps)
            .map(|s| {
                let f = from + (to - from) * s as f64 / steps as f64;
                let a = std::f32::consts::PI * (1.0 + f as f32);
                pos2(c.x + r * a.cos(), c.y + r * a.sin())
            })
            .collect();
        painter.circle_filled(pts[0], width / 2.0, color);
        painter.circle_filled(*pts.last().unwrap(), width / 2.0, color);
        painter.add(Shape::line(pts, Stroke::new(width, color)));
    };
    arc(0.0, 1.0, alpha(t.ink_ghost, 0.6));
    let mut start = 0.0;
    let gap = 0.05;
    for (f, color) in segments {
        if *f <= 0.004 {
            continue;
        }
        let end = (start + f).min(1.0);
        let a = start + if start > 0.0 { gap / 2.0 } else { 0.0 };
        let b = (end - gap / 2.0).max(a + 0.002);
        arc(a, b, *color);
        start = end;
    }
}

pub fn dot_matrix(ui: &mut Ui, t: &Theme, rows: &[Vec<f64>], color: Color32, height: f32) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if cols == 0 {
        return;
    }
    let gap = 3.0;
    let cell = ((w - gap * (cols as f32 - 1.0)) / cols as f32).min((height - gap * (rows.len() as f32 - 1.0)) / rows.len() as f32).max(1.0);
    let p = ui.painter();
    for (r, row) in rows.iter().enumerate() {
        for (c, v) in row.iter().enumerate() {
            let rr =
                Rect::from_min_size(pos2(rect.left() + c as f32 * (cell + gap), rect.top() + r as f32 * (cell + gap)), Vec2::splat(cell));
            let level = v.clamp(0.0, 1.0) as f32;
            let fill = if level < 0.04 { alpha(t.ink_ghost, 0.55) } else { alpha(color, 0.18 + 0.82 * level) };
            p.rect_filled(rr, cell * 0.22, fill);
        }
    }
}

pub fn core_bars(ui: &mut Ui, t: &Theme, values: &[f64], kinds: &[crate::data::CoreKind], color: Color32, height: f32) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    let n = values.len().max(1);
    let gap = if n > 24 { 3.0 } else { 6.0 };
    let bw = (w - gap * (n as f32 - 1.0)) / n as f32;
    let label_h = if bw >= 14.0 { 18.0 } else { 0.0 };
    let p = ui.painter();
    let mut hovered = None;
    for (i, v) in values.iter().enumerate() {
        let x = rect.left() + i as f32 * (bw + gap);
        let track = Rect::from_min_size(pos2(x, rect.top()), vec2(bw, height - label_h));
        let rad = (bw / 2.0).min(5.0);
        p.rect_filled(track, rad, alpha(t.ink_ghost, 0.45));
        let h = (track.height() * v.clamp(0.0, 1.0) as f32).max(3.0);
        let eff = kinds.get(i) == Some(&crate::data::CoreKind::Efficiency);
        p.rect_filled(Rect::from_min_max(pos2(x, track.bottom() - h), track.max), rad, if eff { alpha(color, 0.6) } else { color });
        if label_h > 0.0 {
            let label = kinds.get(i).map(|k| k.letter().to_string()).unwrap_or_else(|| i.to_string());
            p.text(pos2(track.center().x, rect.bottom() - 6.0), Align2::CENTER_CENTER, label, theme::mono(10.0), t.ink_faint);
        }
        if resp.hover_pos().is_some_and(|hp| hp.x >= x && hp.x < x + bw + gap) {
            hovered = Some((i, track));
        }
    }
    if let Some((i, track)) = hovered {
        tooltip(p, t, pos2(track.center().x, track.top() + 12.0), &[format!("Core {}: {}", i, fmt::percent(values[i]))], rect);
    }
}

pub fn dot_columns(ui: &mut Ui, t: &Theme, values: &[f64], max: f64, color: Color32, height: f32) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    let dot = 5.0;
    let gap = 2.0;
    let cols = (w / (dot + gap)) as usize;
    let rows = (height / (dot + gap)) as usize;
    let data: Vec<f64> = values.iter().rev().take(cols).rev().copied().collect();
    let offset = cols.saturating_sub(data.len());
    let p = ui.painter();
    for c in 0..cols {
        let v = if c >= offset { data[c - offset] } else { 0.0 };
        let filled = ((v / max.max(1e-4)).clamp(0.0, 1.0) * rows as f64) as usize;
        for r in 0..rows {
            let center = pos2(rect.left() + c as f32 * (dot + gap) + dot / 2.0, rect.bottom() - r as f32 * (dot + gap) - dot / 2.0);
            p.circle_filled(center, dot / 2.0, if r < filled { color } else { alpha(t.ink_ghost, 0.35) });
        }
    }
}

pub fn hex_cloud(ui: &mut Ui, t: &Theme, items: &[(f64, Color32)], total: f64, cell: f32, height: f32) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    let r = cell / 2.0;
    let hw = 3f32.sqrt() * r;
    let hh = 1.5 * r;
    let cols = (w / hw) as usize;
    let rows = ((height - r) / hh) as usize;
    let mut cells = vec![];
    for row in 0..rows {
        for col in 0..cols {
            let x = col as f32 * hw + if row % 2 == 1 { hw / 2.0 } else { 0.0 } + hw / 2.0;
            if x + hw / 2.0 > w {
                continue;
            }
            cells.push(pos2(rect.left() + x, rect.top() + row as f32 * hh + r));
        }
    }
    let center = rect.center();
    let dist = |p: &Pos2| ((p.x - center.x).powi(2) + ((p.y - center.y) * 1.25).powi(2)).sqrt();
    let mut by_dist: Vec<usize> = (0..cells.len()).collect();
    by_dist.sort_by(|a, b| dist(&cells[*a]).total_cmp(&dist(&cells[*b])));
    let budget = (cells.len() as f64 * 0.82) as usize;
    let mut used: Vec<usize> = by_dist.into_iter().take(budget).collect();
    used.sort_by(|a, b| {
        let ang = |p: &Pos2| (p.y - center.y).atan2(p.x - center.x);
        ang(&cells[*a]).total_cmp(&ang(&cells[*b]))
    });
    let mut colors = vec![None; cells.len()];
    let mut idx = 0;
    for (v, c) in items {
        let n = (v / total.max(1.0) * budget as f64).round() as usize;
        for _ in 0..n {
            if idx < used.len() {
                colors[used[idx]] = Some(*c);
                idx += 1;
            }
        }
    }
    let p = ui.painter();
    for (i, c) in cells.iter().enumerate() {
        let pts: Vec<Pos2> = (0..6)
            .map(|k| {
                let a = k as f32 * std::f32::consts::PI / 3.0 + std::f32::consts::PI / 6.0;
                pos2(c.x + a.cos() * (r - 1.2), c.y + a.sin() * (r - 1.2))
            })
            .collect();
        p.add(Shape::convex_polygon(pts, colors[i].unwrap_or(alpha(t.ink_ghost, 0.35)), Stroke::NONE));
    }
}

pub struct StackSeg {
    pub label: &'static str,
    pub value: f64,
    pub color: Color32,
    pub hatched: bool,
}

pub fn stack_bar(ui: &mut Ui, t: &Theme, segments: &[StackSeg], total: f64, height: f32) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    let visible: Vec<&StackSeg> = segments.iter().filter(|s| s.value > 0.0).collect();
    let gap = 3.0;
    let usable = w - gap * (visible.len().saturating_sub(1)) as f32;
    let mut x = rect.left();
    let p = ui.painter();
    let mut hover = None;
    for s in visible {
        let sw = (usable * (s.value / total.max(1.0)) as f32).max(3.0);
        let r = Rect::from_min_size(pos2(x, rect.top()), vec2(sw.min(rect.right() - x), height));
        p.rect_filled(r, 6.0, if s.hatched { alpha(s.color, 0.22) } else { s.color });
        if s.hatched {
            let clip = p.with_clip_rect(r.shrink(0.5));
            let mut hx = r.left() - height;
            while hx < r.right() {
                clip.line_segment([pos2(hx, r.bottom()), pos2(hx + height, r.top())], Stroke::new(1.6, alpha(s.color, 0.7)));
                hx += 5.0;
            }
        }
        if resp.hover_pos().is_some_and(|h| r.contains(h)) {
            hover = Some((s, r));
        }
        x += sw + gap;
    }
    if let Some((s, r)) = hover {
        tooltip(
            p,
            t,
            pos2(r.center().x, rect.top() - 14.0),
            &[format!("{} {}", s.label, fmt::bytes(s.value))],
            rect.expand2(vec2(0.0, 30.0)),
        );
    }
}

pub struct Zone<'a> {
    pub label: &'a str,
    pub share: f64,
    pub values: Vec<f64>,
    pub color: Color32,
    pub label_color: Color32,
    pub emphasized: bool,
}

fn resample(values: &[f64], n: usize) -> Vec<f64> {
    if values.is_empty() {
        return vec![0.0; n];
    }
    (0..n)
        .map(|i| {
            let a = i * values.len() / n;
            let b = ((i + 1) * values.len() / n).max(a + 1).min(values.len());
            let a = a.min(values.len() - 1);
            let s = &values[a..b.max(a + 1)];
            s.iter().sum::<f64>() / s.len() as f64
        })
        .collect()
}

pub fn share_timeline(ui: &mut Ui, t: &Theme, zones: &[Zone], axis: &[String], height: f32) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    let chart = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - 58.0));
    let band = Rect::from_min_size(pos2(rect.left(), chart.bottom() + 10.0), vec2(w, 30.0));
    let sum = zones.iter().map(|z| z.share).sum::<f64>().max(1e-4);
    let mut widths: Vec<f32> = zones.iter().map(|z| (w * (z.share / sum) as f32).max(70.0)).collect();
    let over = widths.iter().sum::<f32>() - w;
    if over > 0.0
        && let Some(i) = (0..widths.len()).max_by(|a, b| widths[*a].total_cmp(&widths[*b]))
    {
        widths[i] -= over;
    }
    let p = ui.painter();
    let mut x = rect.left();
    let mut tip = None;
    for (zi, z) in zones.iter().enumerate() {
        let zw = widths[zi];
        p.rect_filled(Rect::from_min_size(pos2(x, chart.top()), vec2(1.2, chart.height())), 0.0, alpha(z.label_color, 0.9));
        p.text(pos2(x + 9.0, chart.top()), Align2::LEFT_TOP, z.label, theme::body(12.0), z.label_color);
        p.text(pos2(x + 9.0, chart.top() + 16.0), Align2::LEFT_TOP, fmt::percent(z.share), theme::body(12.0), alpha(z.label_color, 0.85));
        let inner_w = zw - 6.0;
        let count = ((inner_w / 13.0) as usize).max(3);
        let bars = resample(&z.values, count);
        let top = bars.iter().copied().fold(0.0, f64::max).max(1e-4);
        let step = inner_w / count as f32;
        let hover_bar = resp
            .hover_pos()
            .filter(|h| h.x >= x + 6.0 && h.x < x + zw && h.y <= chart.bottom())
            .map(|h| (((h.x - x - 6.0) / step) as usize).min(count - 1));
        for (i, v) in bars.iter().enumerate() {
            let norm = (v / top).clamp(0.0, 1.0) as f32;
            let h = ((0.35 + 0.65 * norm) * (chart.height() - 52.0)).max(14.0);
            let bx = x + 6.0 + i as f32 * step + step / 2.0;
            let r = Rect::from_min_size(pos2(bx - 0.8, chart.bottom() - h), vec2(1.6, h));
            let is_hover = hover_bar == Some(i);
            if is_hover {
                p.rect_filled(r.expand(3.0), 4.0, t.ink_ghost);
                tip = Some((pos2(bx, chart.top() + 52.0), fmt::percent(*v)));
            }
            p.rect_filled(r, 0.0, alpha(z.color, if hover_bar.is_none() || is_hover { 1.0 } else { 0.6 }));
        }
        x += zw;
    }
    let mut mesh = Mesh::default();
    let steps = 60;
    for s in 0..=steps {
        let u = s as f32 / steps as f32;
        let wave = 0.27 + 0.08 * (u * std::f32::consts::TAU * 1.4 + 0.6).sin();
        let px = band.left() + u * w;
        mesh.colored_vertex(pos2(px, band.top() + band.height() * wave), t.panel);
        mesh.colored_vertex(pos2(px, band.bottom()), t.panel);
        if s > 0 {
            let b = s * 2;
            mesh.add_triangle(b - 2, b - 1, b);
            mesh.add_triangle(b - 1, b, b + 1);
        }
    }
    p.add(Shape::mesh(mesh));
    let mut x = band.left();
    for (zi, z) in zones.iter().enumerate() {
        if z.emphasized {
            p.rect_filled(Rect::from_min_size(pos2(x, band.top()), vec2(widths[zi], band.height())), 0.0, z.color);
        }
        x += widths[zi];
    }
    let n = axis.len().max(2) - 1;
    for (i, a) in axis.iter().enumerate() {
        let ax = band.left() + w * i as f32 / n as f32;
        let align = if i == 0 {
            Align2::LEFT_TOP
        } else if i == n {
            Align2::RIGHT_TOP
        } else {
            Align2::CENTER_TOP
        };
        p.text(pos2(ax, band.bottom() + 10.0), align, a, theme::mono(11.0), t.ink_faint);
    }
    if let Some((pos, s)) = tip {
        tooltip(p, t, pos, &[s], rect);
    }
}

pub fn axis_row(ui: &mut Ui, t: &Theme, axis: &[String]) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 14.0), Sense::hover());
    let n = axis.len().max(2) - 1;
    for (i, a) in axis.iter().enumerate() {
        let x = rect.left() + w * i as f32 / n as f32;
        let align = if i == 0 {
            Align2::LEFT_CENTER
        } else if i == n {
            Align2::RIGHT_CENTER
        } else {
            Align2::CENTER_CENTER
        };
        ui.painter().text(pos2(x, rect.center().y), align, a, theme::mono(11.0), t.ink_faint);
    }
}

// ---------- machine illustration ----------

fn quad(painter: &egui::Painter, pts: [Pos2; 4], cols: [Color32; 4]) {
    let mut m = egui::epaint::Mesh::default();
    for (p, c) in pts.iter().zip(cols) {
        m.colored_vertex(*p, c);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(m));
}

fn grad_rect(painter: &egui::Painter, r: Rect, cols: [Color32; 4]) {
    quad(painter, [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()], cols);
}

fn wallpaper(painter: &egui::Painter, t: &Theme, r: Rect) {
    let p = painter.with_clip_rect(r.intersect(painter.clip_rect()));
    grad_rect(&p, r, [theme::hex(0x1F2A5C), theme::hex(0x6B3FA0), theme::hex(0xE66AA6), t.accent]);
    let wave = |y0: f32, amp: f32, col: Color32| {
        let n = 40u32;
        let mut m = egui::epaint::Mesh::default();
        for i in 0..=n {
            let x = r.left() + r.width() * i as f32 / n as f32;
            let k = i as f32 / n as f32 * std::f32::consts::PI * 1.6;
            m.colored_vertex(pos2(x, r.top() + r.height() * (y0 + amp * k.sin())), col);
            m.colored_vertex(pos2(x, r.bottom()), col);
        }
        for i in 0..n {
            let a = i * 2;
            m.add_triangle(a, a + 1, a + 2);
            m.add_triangle(a + 1, a + 3, a + 2);
        }
        p.add(Shape::mesh(m));
    };
    wave(0.55, 0.12, alpha(Color32::WHITE, 0.10));
    wave(0.72, -0.10, alpha(theme::hex(0x0B0B0D), 0.18));
    quad(
        &p,
        [r.left_top(), pos2(r.left() + r.width() * 0.45, r.top()), pos2(r.left() + r.width() * 0.15, r.bottom()), r.left_bottom()],
        [alpha(Color32::WHITE, 0.10), Color32::TRANSPARENT, Color32::TRANSPARENT, alpha(Color32::WHITE, 0.04)],
    );
}

fn ground_shadow(painter: &egui::Painter, center: Pos2, w: f32, h: f32, dark: bool) {
    for k in 0..6 {
        let f = 1.0 - k as f32 / 6.0;
        let a = if dark { 0.10 } else { 0.05 };
        painter.add(egui::epaint::EllipseShape::filled(center, vec2(w * (0.6 + 0.4 * f), h * (0.6 + 0.4 * f)), alpha(Color32::BLACK, a)));
    }
}

pub fn machine_art(painter: &egui::Painter, t: &Theme, rect: Rect, form: FormFactor) {
    let alu_hi = if t.dark { theme::hex(0x8E9096) } else { theme::hex(0xE4E5E9) };
    let alu_lo = if t.dark { theme::hex(0x55575C) } else { theme::hex(0xB4B6BC) };
    let edge = if t.dark { theme::hex(0x2A2B2F) } else { theme::hex(0x9A9CA2) };
    let bezel = theme::hex(0x111113);
    let c = rect.center();
    let s = rect.height().min(rect.width() / 1.3);
    let display = |r: Rect, radius: f32, inset: f32| {
        painter.rect_filled(r, radius, bezel);
        painter.rect_stroke(r, radius, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        wallpaper(painter, t, r.shrink(inset));
    };
    let monitor = |r: Rect| {
        display(r, s * 0.025, s * 0.018);
        let neck = Rect::from_min_max(pos2(r.center().x - s * 0.05, r.bottom()), pos2(r.center().x + s * 0.05, r.bottom() + s * 0.15));
        grad_rect(painter, neck, [alu_hi, alu_lo, alu_lo, alu_hi]);
        let foot = Rect::from_center_size(pos2(r.center().x, neck.bottom() + s * 0.012), vec2(s * 0.34, s * 0.025));
        ground_shadow(painter, pos2(foot.center().x, foot.bottom() + s * 0.01), s * 0.24, s * 0.025, t.dark);
        painter.rect_filled(foot, s * 0.012, alu_lo);
        painter.rect_filled(Rect::from_min_size(foot.min, vec2(foot.width(), foot.height() * 0.45)), s * 0.012, alu_hi);
    };
    match form {
        FormFactor::Laptop | FormFactor::Convertible | FormFactor::Unknown => {
            let lid = Rect::from_center_size(pos2(c.x, c.y - s * 0.08), vec2(s * 1.0, s * 0.64));
            display(lid, s * 0.03, s * 0.03);
            let top = lid.bottom();
            let (l, r) = (lid.left() - s * 0.1, lid.right() + s * 0.1);
            ground_shadow(painter, pos2(c.x, top + s * 0.06), s * 0.62, s * 0.035, t.dark);
            quad(
                painter,
                [pos2(lid.left() - s * 0.02, top), pos2(lid.right() + s * 0.02, top), pos2(r, top + s * 0.035), pos2(l, top + s * 0.035)],
                [alu_hi, alu_hi, alu_lo, alu_lo],
            );
            let lip = Rect::from_min_max(pos2(l, top + s * 0.035), pos2(r, top + s * 0.05));
            painter.rect_filled(lip, CornerRadius { nw: 0, ne: 0, sw: (s * 0.02) as u8, se: (s * 0.02) as u8 }, alu_lo);
            let notch = Rect::from_center_size(pos2(c.x, top + s * 0.008), vec2(s * 0.16, s * 0.012));
            painter.rect_filled(notch, s * 0.006, alpha(edge, 0.6));
        }
        FormFactor::Desktop | FormFactor::AllInOne => {
            let mon = Rect::from_center_size(pos2(c.x, c.y - s * 0.12), vec2(s * 1.05, s * 0.66));
            if form == FormFactor::AllInOne {
                let chin = Rect::from_min_max(pos2(mon.left(), mon.bottom() - s * 0.08), mon.max);
                display(Rect::from_min_max(mon.min, pos2(mon.right(), chin.top() + s * 0.02)), s * 0.025, s * 0.018);
                grad_rect(painter, chin, [alu_hi, alu_hi, alu_lo, alu_lo]);
                let neck = Rect::from_min_max(pos2(c.x - s * 0.07, mon.bottom()), pos2(c.x + s * 0.07, mon.bottom() + s * 0.12));
                grad_rect(painter, neck, [alu_hi, alu_lo, alu_lo, alu_hi]);
                let foot = Rect::from_center_size(pos2(c.x, neck.bottom() + s * 0.01), vec2(s * 0.36, s * 0.022));
                ground_shadow(painter, pos2(c.x, foot.bottom() + s * 0.01), s * 0.26, s * 0.025, t.dark);
                painter.rect_filled(foot, s * 0.01, alu_lo);
            } else {
                monitor(mon);
            }
        }
        FormFactor::Tower | FormFactor::Server => {
            let mon = Rect::from_center_size(pos2(c.x - s * 0.16, c.y - s * 0.1), vec2(s * 0.82, s * 0.52));
            monitor(mon);
            let tower = Rect::from_min_size(pos2(mon.right() + s * 0.07, c.y - s * 0.42), vec2(s * 0.3, s * 0.8));
            ground_shadow(painter, pos2(tower.center().x, tower.bottom() + s * 0.01), s * 0.2, s * 0.025, t.dark);
            painter.rect_filled(tower, s * 0.025, theme::hex(0x1B1C1F));
            let glass = tower.shrink2(vec2(s * 0.02, s * 0.03));
            grad_rect(painter, glass, [theme::hex(0x2A2C31), theme::hex(0x202226), theme::hex(0x15161A), theme::hex(0x1B1C20)]);
            painter.rect_filled(
                Rect::from_min_size(pos2(glass.left(), glass.top()), vec2(s * 0.008, glass.height())),
                0.0,
                alpha(t.accent, 0.9),
            );
            for k in 0..3 {
                let fc = pos2(glass.center().x + s * 0.01, glass.top() + glass.height() * (0.22 + k as f32 * 0.27));
                painter.circle_stroke(fc, s * 0.06, Stroke::new(s * 0.008, alpha(t.accent, 0.55)));
                painter.circle_filled(fc, s * 0.015, alpha(Color32::WHITE, 0.15));
            }
        }
        FormFactor::Mini => {
            let mon = Rect::from_center_size(pos2(c.x, c.y - s * 0.18), vec2(s * 0.92, s * 0.54));
            monitor(mon);
            let boxr = Rect::from_center_size(pos2(c.x + s * 0.32, mon.bottom() + s * 0.16), vec2(s * 0.3, s * 0.09));
            ground_shadow(painter, pos2(boxr.center().x, boxr.bottom() + s * 0.01), s * 0.18, s * 0.02, t.dark);
            painter.rect_filled(boxr, s * 0.02, alu_lo);
            painter.rect_filled(Rect::from_min_size(boxr.min, vec2(boxr.width(), boxr.height() * 0.4)), s * 0.02, alu_hi);
            painter.circle_filled(pos2(boxr.left() + s * 0.04, boxr.bottom() - s * 0.03), s * 0.008, alpha(Color32::WHITE, 0.9));
        }
        FormFactor::Tablet => {
            let tab = Rect::from_center_size(c, vec2(s * 1.0, s * 0.72));
            ground_shadow(painter, pos2(c.x, tab.bottom() + s * 0.03), s * 0.55, s * 0.03, t.dark);
            display(tab, s * 0.06, s * 0.04);
        }
    }
}

pub fn bar_history(
    ui: &mut Ui,
    t: &Theme,
    values: &[f64],
    max: Option<f64>,
    color: Color32,
    bar_w: f32,
    height: f32,
    format: &dyn Fn(f64) -> String,
) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    let n = values.len().max(1);
    let step = w / n as f32;
    let top = max.unwrap_or_else(|| values.iter().copied().fold(0.0, f64::max)).max(0.0001);
    let hover = resp.hover_pos().map(|p| (((p.x - rect.left()) / step) as usize).min(n - 1));
    let p = ui.painter();
    let usable = (height - 26.0).max(4.0);
    let bar = |v: f64| (((v / top).clamp(0.0, 1.0)) as f32 * usable).max(2.0);
    for (i, v) in values.iter().enumerate() {
        let h = bar(*v);
        let x = rect.left() + i as f32 * step + (step - bar_w) / 2.0;
        let r = Rect::from_min_size(pos2(x, rect.bottom() - h), vec2(bar_w, h));
        let mut c = color;
        if let Some(hi) = hover {
            if hi == i {
                p.rect_filled(r.expand2(vec2(3.0, 0.0)).with_min_y(r.top() - 3.0), (bar_w + 6.0) / 2.0, t.ink_ghost);
            } else {
                c = alpha(color, 0.55);
            }
        }
        p.rect_filled(r, bar_w / 2.0, c);
    }
    if let Some(hi) = hover
        && let Some(v) = values.get(hi)
    {
        let x = rect.left() + (hi as f32 + 0.5) * step;
        tooltip(p, t, pos2(x, rect.bottom() - bar(*v) - 16.0), &[format(*v)], rect);
    }
}

pub fn tick_ring(painter: &egui::Painter, t: &Theme, rect: Rect, fraction: f64, color: Color32, ticks: usize) {
    let c = rect.center();
    let outer = rect.width().min(rect.height()) / 2.0;
    let inner = outer - 10.0;
    let on = (ticks as f64 * fraction.clamp(0.0, 1.0)) as usize;
    for i in 0..ticks {
        let a = i as f32 / ticks as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let d = Vec2::angled(a);
        painter.line_segment([c + d * inner, c + d * outer], Stroke::new(2.0, if i < on { color } else { t.ink_ghost }));
    }
    painter.circle_stroke(c, inner - 8.0, Stroke::new(1.0, t.line_soft));
}

fn photo_texture(ctx: &egui::Context, path: &std::path::Path) -> Option<egui::TextureHandle> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    type Key = (std::path::PathBuf, Option<std::time::SystemTime>);
    static CACHE: OnceLock<Mutex<HashMap<Key, Option<egui::TextureHandle>>>> = OnceLock::new();
    let mut cache = CACHE.get_or_init(Default::default).lock().ok()?;
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    cache
        .entry((path.to_path_buf(), mtime))
        .or_insert_with(|| {
            let img = image::open(path).ok()?.into_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
            Some(ctx.load_texture(format!("machine-photo-{}", path.display()), color, egui::TextureOptions::LINEAR))
        })
        .clone()
}

pub fn machine_image(ui: &Ui, t: &Theme, rect: Rect, m: &crate::data::MachineInfo) {
    if let Some(tex) = m.photo.as_deref().and_then(|p| photo_texture(ui.ctx(), p)) {
        let s = tex.resolution_vec2();
        let k = (rect.width() / s.x).min(rect.height() / s.y);
        let r = Rect::from_center_size(rect.center(), s * k);
        ui.painter().image(tex.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        return;
    }
    machine_art(ui.painter(), t, rect, m.form);
}
