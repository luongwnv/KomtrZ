use super::Ctx;
use crate::app::Page;
use crate::data::Volume;
use crate::features::storage::{self as sm, Hint, Item, Kind, MapCell, P, Target};
use crate::fmt;
use crate::theme::{self, Theme, alpha, hex};
use crate::widgets as w;
use egui::text::LayoutJob;
use egui::{
    Align, Align2, Color32, CursorIcon, FontId, Frame, Layout, Margin, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, TextFormat,
    Ui, UiBuilder, pos2, vec2,
};
use egui_phosphor::{bold as pr, fill as pf};
use std::time::Instant;

const SUMMARY_W: f32 = 380.0;
const MAP_PAD: f32 = 14.0;
const MAC: bool = cfg!(target_os = "macos");
const BIN: &str = if MAC { "Trash" } else { "Recycle Bin" };

struct MapColors {
    canvas: Color32,
    dark: Color32,
    mid: Color32,
    light: Color32,
    pale: Color32,
    ink_on_dark: Color32,
    ink_on_light: Color32,
}

fn map_colors(t: &Theme) -> MapColors {
    let p = |l: u32, d: u32| hex(if t.dark { d } else { l });
    MapColors {
        canvas: p(0xEEECE6, 0x141413),
        dark: p(0x2B2A28, 0xE9E6DE),
        mid: p(0x6E6C68, 0x8C8983),
        light: p(0xD6D3CB, 0x3A3936),
        pale: p(0xE3E0D8, 0x262523),
        ink_on_dark: p(0xF4F2EC, 0x1A1918),
        ink_on_light: p(0x2B2A28, 0xE9E6DE),
    }
}

fn compact_size(b: u64) -> String {
    let (n, u) = fmt::bytes_parts(b as f64);
    format!("{n} {}", &u[..1])
}

fn parts0(b: u64) -> (String, String) {
    let mut v = b as f64;
    let units = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    (format!("{v:.0}"), units[i].to_string())
}

fn ago(at: Instant) -> String {
    let s = at.elapsed().as_secs();
    match s {
        0..60 => "Just now".into(),
        60..3600 => format!("{}m ago", s / 60),
        3600..86400 => format!("{}h ago", s / 3600),
        _ if s / 86400 == 1 => "Yesterday".into(),
        _ => format!("{} days ago", s / 86400),
    }
}

fn target_for(v: &Volume, system: bool) -> Target {
    Target::Volume { mount: v.mount.clone(), title: v.title(), total: v.total as u64, free: v.available as u64, system }
}

pub fn show(ui: &mut Ui, c: &mut Ctx) {
    let ctx = ui.ctx().clone();
    let mock = c.source == "Mock" || !(cfg!(windows) || MAC);
    let (need_scan, need_clean) = {
        let mut st = sm::store();
        if let Some(toast) = st.toast.take() {
            c.toast = Some(toast);
        }
        if st.target.is_none() {
            st.mock = mock;
        }
        (st.root.is_none() && !st.scanning && st.target.is_none(), st.clean_scanned.is_none() && !st.clean_busy)
    };
    if need_scan && let Some(v) = c.f.s.disk.system() {
        sm::scan(&ctx, target_for(v, true), mock);
    }
    if need_clean {
        sm::clean_scan(&ctx);
    }

    let avail = ui.available_size();
    let height =
        if avail.y.is_finite() && avail.y > 360.0 && avail.y < 4000.0 { avail.y } else { (ctx.content_rect().height() - 120.0).max(560.0) };
    let (rect, _) = ui.allocate_exact_size(vec2(avail.x, height), Sense::hover());
    let left = Rect::from_min_size(rect.min, vec2(SUMMARY_W, height));
    let right = Rect::from_min_max(pos2(rect.left() + SUMMARY_W, rect.top()), rect.max);
    summary(&mut ui.new_child(UiBuilder::new().max_rect(left).layout(Layout::top_down(Align::Min))), c);
    map_area(&mut ui.new_child(UiBuilder::new().max_rect(right).layout(Layout::top_down(Align::Min))), c);
    dialogs(ui, c);
}

// ---------- summary ----------

fn story(root: &sm::Node) -> String {
    let mut cats: Vec<&sm::Node> = root.children.iter().filter(|n| n.kind != Kind::Free && n.kind != Kind::System).collect();
    cats.sort_by_key(|n| std::cmp::Reverse(n.size));
    cats.truncate(3);
    if cats.is_empty() {
        return String::new();
    }
    let categorized = root.id == "root";
    let pieces: Vec<String> = cats
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let name = if categorized { c.name.to_lowercase() } else { c.name.clone() };
            let tops: Vec<&str> = c.children.iter().take(2).map(|n| n.name.as_str()).collect();
            if i == 0 && !tops.is_empty() {
                format!("{name} ({}, mainly {})", compact_size(c.size), tops.join(" and "))
            } else {
                format!("{name} ({})", compact_size(c.size))
            }
        })
        .collect();
    let list = if pieces.len() > 1 {
        format!("{} and {}", pieces[..pieces.len() - 1].join(", "), pieces[pieces.len() - 1])
    } else {
        pieces[0].clone()
    };
    format!("Most of the space went to {list}.")
}

fn wrapped(ui: &mut Ui, text: impl Into<String>, font: FontId, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text.into()).font(font).color(color)).wrap().selectable(false));
}

fn summary(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let (free_now, selected_safe, safe, total_found, clean_scanned, busy, story_text, selected) = {
        let st = sm::store();
        let fallback = c.f.s.disk.system().map(|v| v.available as u64).unwrap_or(0);
        let free = if st.volume_free > 0 { st.volume_free } else { fallback };
        (
            free,
            st.selected_safe(),
            st.safe_items(),
            st.total_found(),
            st.clean_scanned.is_some(),
            st.clean_busy,
            st.root.as_ref().map(story),
            st.selected.clone(),
        )
    };
    let safe_total: u64 = safe.iter().map(|i| i.size).sum();
    let mut toggle: Option<String> = None;
    let mut select_all = false;
    let mut clean = false;
    egui::ScrollArea::vertical()
        .id_salt("storage-summary")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let width = SUMMARY_W - 26.0;
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 18.0;
            ui.add_space(4.0 - 18.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (n, u) = parts0(free_now + selected_safe);
                let mut job = LayoutJob::default();
                job.append(&n, 0.0, TextFormat { font_id: theme::light(64.0), color: t.ink, ..Default::default() });
                job.append(&u[..1], 4.0, TextFormat { font_id: theme::light(22.0), color: t.ink_soft, ..Default::default() });
                ui.add(egui::Label::new(job).selectable(false));
                ui.vertical(|ui| {
                    ui.add_space(14.0);
                    wrapped(
                        ui,
                        format!("Free after cleaning the selection (now {})", compact_size(free_now)),
                        theme::body(13.0),
                        t.ink_soft,
                    );
                });
            });
            if clean_scanned {
                wrapped(
                    ui,
                    format!("{} can be cleaned, and {} of it is safe to delete.", compact_size(total_found), compact_size(safe_total)),
                    theme::body(18.0),
                    t.ink,
                );
            }
            if let Some(s) = &story_text
                && !s.is_empty()
            {
                wrapped(ui, s, theme::body(13.0), t.ink_soft);
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let (hr, _) = ui.allocate_exact_size(vec2(width, 38.0), Sense::hover());
                let p = ui.painter();
                p.circle_filled(pos2(hr.left() + 4.5, hr.center().y), 4.5, t.ink);
                p.text(pos2(hr.left() + 17.0, hr.center().y), Align2::LEFT_CENTER, "Safe to clean", theme::medium(13.0), t.ink);
                let sel = ui.painter().layout_no_wrap("Select all".into(), theme::body(12.0), t.ink);
                let sel_rect = Rect::from_min_size(pos2(hr.right() - sel.size().x, hr.center().y - sel.size().y / 2.0), sel.size());
                let sel_resp =
                    ui.interact(sel_rect, ui.scope_id().with("select-all"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                let p = ui.painter();
                p.galley(sel_rect.min, sel, t.ink);
                p.line_segment(
                    [pos2(sel_rect.left(), sel_rect.bottom()), pos2(sel_rect.right(), sel_rect.bottom())],
                    Stroke::new(1.0, t.ink),
                );
                p.text(
                    pos2(sel_rect.left() - 10.0, hr.center().y),
                    Align2::RIGHT_CENTER,
                    format!("{} selected / {}", compact_size(selected_safe), compact_size(safe_total)),
                    theme::mono(12.0),
                    t.ink,
                );
                p.line_segment([pos2(hr.left(), hr.bottom() - 0.5), pos2(hr.right(), hr.bottom() - 0.5)], Stroke::new(1.0, t.line));
                if sel_resp.clicked() {
                    select_all = true;
                }
                if busy && safe.is_empty() {
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(14.0).color(t.ink_soft));
                        w::text(ui, "Looking through caches and logs", theme::body(12.0), t.ink_soft);
                    });
                    ui.add_space(12.0);
                }
                for item in safe.iter().take(9) {
                    let on = selected.contains(&item.id);
                    let (r, resp) = ui.allocate_exact_size(vec2(width, 38.0), Sense::click());
                    let p = ui.painter();
                    let bx = Rect::from_min_size(pos2(r.left(), r.center().y - 8.0), vec2(16.0, 16.0));
                    if on {
                        p.rect_filled(bx, 4.0, t.selected);
                        p.text(bx.center(), Align2::CENTER_CENTER, pr::CHECK, theme::icon(11.0), t.inverse);
                        p.text(bx.center() + vec2(0.4, 0.0), Align2::CENTER_CENTER, pr::CHECK, theme::icon(11.0), t.inverse);
                    } else {
                        p.rect_filled(bx, 4.0, t.raised);
                        p.rect_stroke(bx, 4.0, Stroke::new(1.0, t.ink_faint), egui::StrokeKind::Inside);
                    }
                    let size = p.layout_no_wrap(compact_size(item.size), theme::mono(12.0), t.ink);
                    let max_name = (r.width() - 26.0 - size.size().x - 12.0).max(40.0);
                    let name = p.layout(item.name.clone(), theme::body(13.0), t.ink, max_name);
                    p.galley(pos2(r.left() + 26.0, r.center().y - name.size().y / 2.0), name, t.ink);
                    p.galley(pos2(r.right() - size.size().x, r.center().y - size.size().y / 2.0), size, t.ink);
                    p.line_segment([pos2(r.left(), r.bottom() - 0.5), pos2(r.right(), r.bottom() - 0.5)], Stroke::new(1.0, t.line_soft));
                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        toggle = Some(item.id.clone());
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let count = safe.iter().filter(|i| selected.contains(&i.id)).count();
                if pill(ui, &t, &format!("Clean {count} items"), None, true, selected_safe > 0 && !busy).clicked() {
                    clean = true;
                }
                if pill(ui, &t, "Review in Cleanup", None, false, true).clicked() {
                    c.nav = Some(Page::Cleanup);
                }
            });
            ui.add_space(4.0);
        });
    let mut st = sm::store();
    if let Some(id) = toggle
        && !st.selected.remove(&id)
    {
        st.selected.insert(id);
    }
    if select_all {
        st.selected.extend(safe.iter().map(|i| i.id.clone()));
    }
    if clean {
        st.confirm_clean = true;
    }
}

fn pill(ui: &mut Ui, t: &Theme, label: &str, glyph: Option<&str>, prominent: bool, enabled: bool) -> Response {
    let font = theme::medium(12.0);
    let g = ui.painter().layout_no_wrap(label.to_string(), font.clone(), t.ink);
    let icon_w = if glyph.is_some() { 20.0 } else { 0.0 };
    let (rect, resp) =
        ui.allocate_exact_size(vec2(g.size().x + icon_w + 28.0, 30.0), if enabled { Sense::click() } else { Sense::hover() });
    let dim = if !enabled {
        0.45
    } else if resp.hovered() {
        0.85
    } else {
        1.0
    };
    let (fg, bg) = if prominent { (t.inverse, t.selected) } else { (t.ink, t.raised) };
    let p = ui.painter();
    p.rect_filled(rect, 15.0, alpha(bg, dim));
    if !prominent {
        p.rect_stroke(rect, 15.0, Stroke::new(1.0, alpha(t.line, dim)), egui::StrokeKind::Inside);
    }
    let mut x = rect.left() + 14.0;
    if let Some(gl) = glyph {
        p.text(pos2(x + 7.0, rect.center().y), Align2::CENTER_CENTER, gl, theme::icon(13.5), alpha(fg, dim));
        x += icon_w;
    }
    p.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, label, font, alpha(fg, dim));
    if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
}

// ---------- map ----------

fn crumb(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let g = ui.painter().layout_no_wrap(text.to_string(), theme::medium(13.0), color);
    let (r, resp) = ui.allocate_exact_size(g.size(), Sense::click());
    ui.painter().galley(r.min, g, color);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn progress_bar(ui: &mut Ui, t: &Theme, width: f32, frac: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(width, 6.0), Sense::hover());
    let bar = Rect::from_center_size(r.center(), vec2(width, 4.0));
    ui.painter().rect_filled(bar, 2.0, alpha(t.ink_ghost, 0.7));
    let fw = (width * frac.clamp(0.0, 1.0)).max(4.0);
    ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(fw, 4.0)), 2.0, t.accent);
}

fn map_area(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let ctx = ui.ctx().clone();
    let mc = map_colors(&t);
    let (root_name, trail, scanning, progress, progress_text, scanned_at, has_root, root_size) = {
        let st = sm::store();
        (
            st.root.as_ref().map(|r| r.name.clone()).or_else(|| st.target.as_ref().map(|t| t.title())),
            st.trail_names(),
            st.scanning,
            st.progress,
            st.progress_text.clone(),
            st.scanned_at,
            st.root.is_some(),
            st.root.as_ref().map(|r| r.size).unwrap_or(1).max(1),
        )
    };
    let home = sm::home();
    let mut go_up: Option<Option<usize>> = None;
    let mut switch: Option<Target> = None;

    let header = Rect::from_min_size(ui.max_rect().min, vec2(ui.max_rect().width(), 30.0));
    let mut hui = ui.new_child(UiBuilder::new().max_rect(header).layout(Layout::left_to_right(Align::Center)));
    hui.spacing_mut().item_spacing.x = 6.0;
    let fallback = if MAC { "Macintosh HD" } else { "Windows (C:)" };
    let root_label = root_name.unwrap_or_else(|| c.f.s.disk.system().map(|v| v.title()).unwrap_or_else(|| fallback.into()));
    if crumb(&mut hui, &root_label, if trail.is_empty() { t.ink } else { t.ink_soft }).clicked() {
        go_up = Some(None);
    }
    let volumes = c.f.s.disk.volumes.clone();
    if !MAC && (volumes.len() > 1 || cfg!(windows)) {
        let (r, resp) = hui.allocate_exact_size(vec2(16.0, 20.0), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Map another drive");
        hui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            pr::CARET_DOWN,
            theme::icon(11.0),
            if resp.hovered() { t.ink } else { t.ink_faint },
        );
        let system_mount = c.f.s.disk.system().map(|v| v.mount.clone()).unwrap_or_default();
        egui::Popup::menu(&resp).show(|ui| {
            ui.set_min_width(220.0);
            for v in &volumes {
                let label = format!("{}   {} free", v.title(), fmt::bytes(v.available));
                if ui.add(egui::Button::new(RichText::new(label).font(theme::body(13.0)))).clicked() {
                    switch = Some(target_for(v, v.mount == system_mount));
                }
            }
            #[cfg(windows)]
            {
                ui.separator();
                if ui.add(egui::Button::new(RichText::new("Choose a folder...").font(theme::body(13.0)))).clicked() {
                    sm::pick_folder(&ctx);
                }
            }
        });
    }
    for (i, n) in trail.iter().enumerate() {
        let (r, _) = hui.allocate_exact_size(vec2(10.0, 20.0), Sense::hover());
        hui.painter().text(r.center(), Align2::CENTER_CENTER, pr::CARET_RIGHT, theme::icon(10.5), t.ink_faint);
        if crumb(&mut hui, n, if i == trail.len() - 1 { t.ink } else { t.ink_soft }).clicked() {
            go_up = Some(Some(i));
        }
    }
    hui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        if pill(ui, &t, "Rescan", Some(pr::ARROW_CLOCKWISE), false, !scanning).clicked() {
            sm::rescan(&ctx);
        }
        if scanning {
            ui.add(egui::Label::new(RichText::new(&progress_text).font(theme::body(12.0)).color(t.ink_soft)).truncate().selectable(false));
            progress_bar(ui, &t, 90.0, progress);
        } else if let Some(at) = scanned_at {
            w::text(ui, format!("Scanned {}", ago(at).to_lowercase()), theme::body(12.0), t.ink_faint);
        }
    });

    let map = Rect::from_min_max(pos2(header.left(), header.bottom() + 10.0), ui.max_rect().max);
    ui.painter().rect_filled(map, 22.0, mc.canvas);
    if !has_root {
        let mut cu = ui.new_child(UiBuilder::new().max_rect(map).layout(Layout::top_down(Align::Center)));
        cu.add_space((map.height() / 2.0 - 40.0).max(0.0));
        cu.spacing_mut().item_spacing.y = 12.0;
        progress_bar(&mut cu, &t, 220.0, progress);
        w::text(&mut cu, &progress_text, theme::body(13.0), t.ink_soft);
        w::text(&mut cu, "Measuring every folder can take a minute on a full disk.", theme::body(12.0), t.ink_faint);
    }
    let content = map.shrink(MAP_PAD);
    sm::request_layout(&ctx, content.width(), content.height());
    let cells = sm::store().layout.cells.clone();
    let resp = ui.interact(map, ui.scope_id().with("storage-map"), Sense::click());
    let hover = resp.hover_pos().and_then(|p| {
        let local = P::new((p.x - content.left()) as f64, (p.y - content.top()) as f64);
        cells.iter().find(|c| sm::geo::contains(&c.poly, local))
    });
    let painter = ui.painter().with_clip_rect(map);
    for cell in cells.iter() {
        paint_cell(&painter, &t, &mc, cell, content.min, hover.is_some_and(|h| h.item.id == cell.item.id));
    }
    if let Some(h) = hover {
        hover_card(ui, &t, h, map, root_size, &home);
    }
    let resp = if hover.is_some_and(|h| h.item.kind != Kind::Free) { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
    if resp.clicked()
        && let Some(h) = hover
    {
        open(&ctx, &h.item);
    }
    if resp.secondary_clicked() {
        sm::store().menu = hover.map(|h| h.item.clone());
    }
    let menu = sm::store().menu.clone();
    if let Some(item) = menu {
        egui::Popup::context_menu(&resp).show(|ui| {
            ui.set_min_width(190.0);
            let b = |ui: &mut Ui, s: &str| ui.add(egui::Button::new(RichText::new(s).font(theme::body(13.0)))).clicked();
            if item.drill && b(ui, "Open") {
                sm::drill(&ctx, &item);
            }
            if let Some(p) = &item.path {
                if b(ui, if MAC { "Show in Finder" } else { "Show in Explorer" }) {
                    sm::reveal(p);
                }
                if b(ui, "Copy Path") {
                    ui.ctx().copy_text(p.clone());
                }
                let lower = p.to_lowercase();
                let sep = if home.contains('\\') { "\\" } else { "/" };
                if lower.starts_with(&(home.to_lowercase() + sep)) && item.kind != Kind::System {
                    ui.separator();
                    if b(ui, &format!("Move to {BIN}...")) {
                        sm::store().trash_target = Some(item.clone());
                    }
                }
            }
            if (item.hint == Hint::Safe || item.kind == Kind::Caches) && b(ui, "Review in Cleanup") {
                c.nav = Some(Page::Cleanup);
            }
        });
    }
    if let Some(target) = switch {
        let mock = sm::store().mock;
        sm::scan(&ctx, target, mock);
    }
    if let Some(i) = go_up {
        sm::store().go_up(i);
    }
}

fn open(ctx: &egui::Context, item: &Item) {
    if item.kind == Kind::Free {
        return;
    }
    if item.drill {
        sm::drill(ctx, item);
    } else if let Some(p) = &item.path {
        sm::reveal(p);
    }
}

fn pts(poly: &[P], origin: Pos2) -> Vec<Pos2> {
    poly.iter().map(|p| pos2(origin.x + p.x as f32, origin.y + p.y as f32)).collect()
}

fn colors(mc: &MapColors, k: Kind) -> (Color32, Color32) {
    match k {
        Kind::User => (mc.dark, mc.ink_on_dark),
        Kind::Apps | Kind::AppData | Kind::Developer => (mc.mid, mc.ink_on_dark),
        Kind::Caches => (mc.light, mc.ink_on_light),
        Kind::System | Kind::Trash => (mc.pale, mc.ink_on_light),
        Kind::Free => (Color32::TRANSPARENT, mc.ink_on_light),
    }
}

fn hint_glyph(h: Hint) -> Option<(&'static str, bool)> {
    match h {
        Hint::Safe => Some((pf::CIRCLE, true)),
        Hint::Partial => Some((pr::CIRCLE_HALF, false)),
        Hint::Review => Some((pr::CIRCLE, false)),
        Hint::None => None,
    }
}

fn glyph_font(fill: bool, size: f32) -> FontId {
    if fill { theme::icon_fill(size) } else { theme::icon(size) }
}

fn paint_cell(p: &egui::Painter, t: &Theme, mc: &MapColors, cell: &MapCell, origin: Pos2, hovered: bool) {
    let outline = pts(&cell.outline, origin);
    let (fill, ink) = colors(mc, cell.item.kind);
    if cell.item.kind == Kind::Free {
        for c in &cell.contours {
            p.add(Shape::closed_line(pts(c, origin), Stroke::new(0.8, alpha(mc.mid, 0.55))));
        }
    } else {
        p.add(Shape::convex_polygon(outline.clone(), fill, Stroke::NONE));
        if cell.item.kind == Kind::Trash {
            p.add(Shape::closed_line(outline.clone(), Stroke::new(2.4, mc.dark)));
        }
    }
    if hovered {
        p.add(Shape::closed_line(outline, Stroke::new(3.0, t.accent)));
    }
    label(p, mc, cell, origin, ink);
}

fn label(p: &egui::Painter, mc: &MapColors, cell: &MapCell, origin: Pos2, ink: Color32) {
    let Some(c) = cell.centroid else { return };
    let c = pos2(origin.x + c.x as f32, origin.y + c.y as f32);
    let (lo, hi) = cell.bounds;
    let (bw, bh) = ((hi.x - lo.x) as f32, (hi.y - lo.y) as f32);
    let area = cell.area;
    let size = compact_size(cell.item.size);
    let icon = hint_glyph(cell.item.hint);
    let fmt = |font: FontId, color: Color32| TextFormat { font_id: font, color, valign: Align::Center, ..Default::default() };
    let place = |job: LayoutJob, center: Pos2| {
        let g = p.layout_job(job);
        let at = center - g.rect.center().to_vec2();
        p.galley(at, g, ink);
    };
    if cell.item.kind == Kind::Free {
        p.text(pos2(c.x, c.y - 9.0), Align2::CENTER_CENTER, "Free", theme::body(15.0), mc.ink_on_light);
        p.text(pos2(c.x, c.y + 10.0), Align2::CENTER_CENTER, size, theme::body(15.0), mc.ink_on_light);
        return;
    }
    if area > 9000.0 && bw > 70.0 && bh > 50.0 {
        let big = area > 40000.0;
        let font = theme::body(if big { 15.0 } else { 12.5 });
        let mut job = LayoutJob { halign: Align::Center, ..Default::default() };
        job.wrap.max_width = (bw * 0.78).min(180.0);
        job.wrap.max_rows = 3;
        if let Some((g, f)) = icon {
            job.append(g, 0.0, fmt(glyph_font(f, 9.0), ink));
            job.append("  ", 0.0, fmt(font.clone(), ink));
        }
        job.append(&cell.item.name, 0.0, fmt(font, ink));
        let g = p.layout_job(job);
        let h = g.rect.height();
        let total = h + 16.0;
        let top = c.y - total / 2.0;
        let at = pos2(c.x, top + h / 2.0) - g.rect.center().to_vec2();
        p.galley(at, g, ink);
        p.text(pos2(c.x, top + h + 9.0), Align2::CENTER_CENTER, size, theme::body(if big { 15.0 } else { 12.0 }), alpha(ink, 0.85));
    } else if area > 2600.0 && bw > 46.0 {
        let mut job = LayoutJob::default();
        if let Some((g, f)) = icon {
            job.append(g, 0.0, fmt(glyph_font(f, 8.0), ink));
            job.append(" ", 0.0, fmt(theme::body(11.0), ink));
        }
        job.append(&size, 0.0, fmt(theme::body(11.0), ink));
        place(job, c);
    } else if area > 500.0
        && let Some((g, f)) = icon
    {
        p.text(c, Align2::CENTER_CENTER, g, glyph_font(f, 8.0), ink);
    }
}

fn middle_truncate(p: &egui::Painter, s: &str, font: &FontId, max: f32) -> String {
    let width = |x: &str| p.layout_no_wrap(x.to_string(), font.clone(), Color32::WHITE).size().x;
    if width(s) <= max {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let mut keep = chars.len();
    while keep > 4 {
        keep -= 1;
        let head: String = chars[..keep / 2].iter().collect();
        let tail: String = chars[chars.len() - (keep - keep / 2)..].iter().collect();
        let cand = format!("{head}...{tail}");
        if width(&cand) <= max {
            return cand;
        }
    }
    s.chars().take(4).collect()
}

fn hover_card(ui: &mut Ui, t: &Theme, cell: &MapCell, map: Rect, total: u64, home: &str) {
    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("storage-hover")));
    let inner_max = 300.0 - 24.0;
    let item = &cell.item;
    let cat = if cell.category_name.is_empty() { item.category.clone() } else { cell.category_name.clone() };
    let mut lines: Vec<(std::sync::Arc<egui::Galley>, Color32)> = vec![];
    let mut cat_job = LayoutJob::single_section(
        cat.to_uppercase(),
        TextFormat { font_id: theme::medium(11.0), color: t.ink_faint, extra_letter_spacing: 0.5, ..Default::default() },
    );
    cat_job.wrap.max_width = inner_max;
    cat_job.wrap.max_rows = 1;
    lines.push((painter.layout_job(cat_job), t.ink_faint));
    lines.push((painter.layout(item.name.clone(), theme::medium(13.0), t.ink, inner_max), t.ink));
    let share = item.size as f64 / total as f64;
    lines.push((
        painter.layout(
            format!("{} / {} of the disk", fmt::bytes(item.size as f64), fmt::percent1(share)),
            theme::mono(12.0),
            t.ink,
            inner_max,
        ),
        t.ink,
    ));
    if let Some(path) = &item.path {
        let shown = if !home.is_empty() && path.to_lowercase().starts_with(&home.to_lowercase()) {
            format!("~{}", &path[home.len()..])
        } else {
            path.clone()
        };
        let font = FontId::monospace(11.0);
        let s = middle_truncate(&painter, &shown, &font, inner_max);
        lines.push((painter.layout_no_wrap(s, font, t.ink_faint), t.ink_faint));
    }
    if item.drill {
        lines.push((painter.layout_no_wrap("Click to look inside".into(), theme::body(12.0), t.ink_soft), t.ink_soft));
    }
    let w = lines.iter().map(|(g, _)| g.size().x).fold(0.0, f32::max).min(inner_max) + 24.0;
    let h = lines.iter().map(|(g, _)| g.size().y).sum::<f32>() + 4.0 * (lines.len() as f32 - 1.0) + 24.0;
    let rect = Rect::from_min_size(pos2(map.right() - 16.0 - w, map.top() + 16.0), vec2(w, h));
    let shadow =
        egui::epaint::Shadow { offset: [0, 4], blur: 20, spread: 0, color: alpha(Color32::BLACK, if t.dark { 0.35 } else { 0.12 }) };
    painter.add(shadow.as_shape(rect, 12));
    painter.rect_filled(rect, 12.0, t.raised);
    let mut y = rect.top() + 12.0;
    for (g, color) in lines {
        let gh = g.size().y;
        painter.galley(pos2(rect.left() + 12.0, y), g, color);
        y += gh + 4.0;
    }
}

// ---------- dialogs ----------

fn modal(ui: &mut Ui, t: &Theme, id: &str, title: &str, message: &str, action: &str) -> Option<bool> {
    let mut result = None;
    egui::Modal::new(egui::Id::unique(id)).frame(Frame::new().fill(t.raised).corner_radius(14.0).inner_margin(Margin::same(22))).show(
        ui.ctx(),
        |ui| {
            ui.set_width(380.0);
            ui.spacing_mut().item_spacing.y = 10.0;
            w::text(ui, title, theme::semibold(16.0), t.ink);
            ui.label(RichText::new(message).font(theme::body(13.0)).color(t.ink_soft));
            ui.add_space(6.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if w::pill_button(ui, t, action, None, true, true, true).clicked() {
                    result = Some(true);
                }
                if w::pill_button(ui, t, "Cancel", None, false, false, true).clicked() {
                    result = Some(false);
                }
            });
        },
    );
    if result.is_none() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        result = Some(false);
    }
    result
}

fn dialogs(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let ctx = ui.ctx().clone();
    let (confirm, selected, trash) = {
        let st = sm::store();
        (st.confirm_clean, st.selected_safe(), st.trash_target.clone())
    };
    if confirm {
        let title = format!("Clean {}?", fmt::bytes(selected as f64));
        let msg = format!("The files are deleted, not moved to the {BIN}. Apps make their caches again as they need them.");
        if let Some(ok) = modal(ui, &t, "storage-clean", &title, &msg, "Clean") {
            sm::store().confirm_clean = false;
            if ok {
                sm::clean_selected(&ctx);
            }
        }
    }
    if let Some(item) = trash {
        let title = format!("Move \u{201C}{}\u{201D} to the {BIN}?", item.name);
        let msg = format!("You can put it back from the {BIN}.");
        if let Some(ok) = modal(ui, &t, "storage-trash", &title, &msg, &format!("Move to {BIN}")) {
            sm::store().trash_target = None;
            if ok && let Some(p) = item.path {
                sm::recycle(&ctx, p);
            }
        }
    }
}
