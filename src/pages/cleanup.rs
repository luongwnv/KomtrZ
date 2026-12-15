use super::{Ctx, hero};
use crate::features::cleanup::{self as model, Item, Kind, Phase};
use crate::fmt;
use crate::icons::Icon;
use crate::theme::{self, RADIUS, Theme, alpha, hex};
use crate::widgets::{self as w, StackSeg};
use egui::{Align, Align2, Color32, CursorIcon, FontId, Frame, Layout, Margin, Painter, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use parking_lot::Mutex;
use std::collections::HashSet;
use std::time::SystemTime;

const MAC: bool = cfg!(target_os = "macos");
const SHADES: [u32; 7] = [0x4CCB6E, 0x3E8BF0, 0xF0873E, 0x8E6CF2, 0xE66AA6, 0xC9A227, 0x7A7A82];

struct UiState {
    expanded: Vec<Kind>,
    confirm: bool,
}

static UI: Mutex<UiState> = Mutex::new(UiState { expanded: Vec::new(), confirm: false });

enum Act {
    Toggle(String),
    SetAll(Vec<String>, bool),
    Expand(Kind),
    Reveal(Item),
    Copy(String),
}

struct View {
    items: Vec<Item>,
    selected: HashSet<String>,
    phase: Phase,
    last_scan: Option<SystemTime>,
    needs_admin: bool,
    needs_disk_access: bool,
    roots: Vec<(String, &'static str)>,
    found: u64,
    chosen: u64,
    busy: bool,
    mock: bool,
}

impl View {
    fn of(&self, k: Kind) -> Vec<&Item> {
        let mut v: Vec<&Item> = self.items.iter().filter(|i| i.kind == k).collect();
        v.sort_by_key(|i| std::cmp::Reverse(i.size));
        v
    }

    fn size(&self, k: Kind) -> u64 {
        self.items.iter().filter(|i| i.kind == k).map(|i| i.size).sum()
    }
}

fn shade(t: &Theme, i: usize) -> Color32 {
    if t.colorful { if i.is_multiple_of(8) { t.primary } else { hex(SHADES[(i % 8) - 1]) } } else { alpha(t.primary, 1.0 - i as f32 * 0.1) }
}

pub fn show(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let ctx = ui.ctx().clone();
    let mock = c.source == "Mock" || !model::REAL;
    if model::with(|m| m.last_scan.is_none() && !m.is_busy()) {
        model::scan(&ctx, mock);
    }
    let v = model::with(|m| View {
        items: m.items.clone(),
        selected: m.selected.clone(),
        phase: m.phase.clone(),
        last_scan: m.last_scan,
        needs_admin: m.needs_admin,
        needs_disk_access: m.needs_disk_access,
        roots: m.roots.clone(),
        found: m.total_found(),
        chosen: m.total_selected(),
        busy: m.is_busy(),
        mock: m.is_mock(),
    });
    if v.busy {
        ctx.request_repaint_after(std::time::Duration::from_millis(120));
    }
    let mut acts: Vec<Act> = vec![];

    {
        let (main, unit) = fmt::bytes_parts(v.found as f64);
        c.sticky = Some(super::Sticky::hero(
            "Found to clean",
            main,
            format!(" {unit}"),
            vec![super::StickyBit::Text(format!("{} chosen of {}", fmt::bytes(v.chosen as f64), fmt::bytes(v.found as f64)))],
        ));
    }
    hero_block(ui, &t, &v, &ctx, mock);
    if v.needs_disk_access {
        disk_access_banner(ui, c);
    }
    if v.needs_admin {
        admin_banner(ui, c, &v);
    }
    if v.items.is_empty() && !v.busy {
        w::card(ui, &t, "", None, false, |ui| {
            ui.add_space(10.0);
            let (title, detail) = if v.last_scan.is_none() {
                (
                    "Scan to see what can be cleaned.",
                    if MAC {
                        "KomtrZ looks through caches, logs, temporary files, developer builds and old installers."
                    } else {
                        "KomtrZ looks through caches, logs, temporary files, developer caches and old installers."
                    },
                )
            } else {
                ("Nothing to clean", "Caches, logs and temporary files take no room worth freeing.")
            };
            w::empty_state(ui, &t, Icon::Cleanup, title, detail);
            ui.add_space(10.0);
        });
    }
    let expanded = UI.lock().expanded.clone();
    for (i, k) in Kind::ALL.iter().enumerate() {
        let list = v.of(*k);
        if !list.is_empty() {
            category(ui, &t, *k, &list, if t.colorful { shade(&t, i) } else { t.primary }, expanded.contains(k), &v, &mut acts);
        }
    }

    for a in acts {
        match a {
            Act::Toggle(id) => model::with(|m| {
                if !m.selected.remove(&id) {
                    m.selected.insert(id);
                }
            }),
            Act::SetAll(ids, on) => model::with(|m| {
                for id in ids {
                    if on {
                        m.selected.insert(id);
                    } else {
                        m.selected.remove(&id);
                    }
                }
            }),
            Act::Expand(k) => {
                let mut s = UI.lock();
                if let Some(p) = s.expanded.iter().position(|x| *x == k) {
                    s.expanded.remove(p);
                } else {
                    s.expanded.push(k);
                }
            }
            Act::Reveal(item) => model::reveal(&item),
            Act::Copy(p) => ctx.copy_text(p),
        }
    }

    confirm_modal(ui, &t, &v, &ctx);
    if let Some(toast) = model::take_toast() {
        c.toast = Some(toast);
    }
}

fn ago(at: SystemTime) -> String {
    let s = SystemTime::now().duration_since(at).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    if s < 60.0 {
        return "Just now".into();
    }
    if s < 3600.0 {
        return format!("{}m ago", (s / 60.0) as u64);
    }
    if s < 86400.0 {
        return format!("{}h ago", (s / 3600.0) as u64);
    }
    let days = (s / 86400.0) as u64;
    match days {
        1 => "Yesterday".into(),
        2..14 => format!("{days} days ago"),
        14..60 => format!("{} weeks ago", days / 7),
        60..730 => format!("{} months ago", days / 30),
        _ => format!("{} years ago", days / 365),
    }
}

fn fit(p: &Painter, s: &str, font: &FontId, max: f32, middle: bool) -> String {
    let width = |x: &str| p.layout_no_wrap(x.to_string(), font.clone(), Color32::WHITE).size().x;
    if width(s) <= max {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    let build = |n: usize| -> String {
        if middle {
            let head = n.div_ceil(2);
            let tail = n / 2;
            let a: String = chars[..head].iter().collect();
            let b: String = chars[chars.len() - tail..].iter().collect();
            format!("{a}...{b}")
        } else {
            format!("{}...", chars[..n].iter().collect::<String>())
        }
    };
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if width(&build(mid)) <= max { lo = mid } else { hi = mid - 1 }
    }
    build(lo)
}

fn hero_block(ui: &mut Ui, t: &Theme, v: &View, ctx: &egui::Context, mock: bool) {
    let (main, unit) = fmt::bytes_parts(v.found as f64);
    let mut caption = format!("{} chosen of {}", fmt::bytes(v.chosen as f64), fmt::bytes(v.found as f64));
    if let Some(at) = v.last_scan {
        caption.push_str(&format!(" / scanned {}", ago(at).to_lowercase()));
    }
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 16.0;
        ui.add_space(6.0);
        hero(ui, t, "Found to clean", &main, &format!(" {unit}"), 72.0, Some(&caption), |ui| {
            let avail = ui.available_width();
            ui.allocate_ui_with_layout(vec2(avail, 30.0), Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                match &v.phase {
                    Phase::Scanning(s) | Phase::Cleaning(s) => {
                        if w::pill_button(ui, t, "Cancel", None, false, false, true).clicked() {
                            model::cancel();
                        }
                        let font = theme::body(12.0);
                        let label = fit(ui.painter(), s, &font, 280.0, false);
                        w::text(ui, label, font, t.ink_soft);
                        ui.add(egui::Spinner::new().size(14.0).color(t.ink_soft));
                    }
                    _ => {
                        let clean = format!("Clean {}", fmt::bytes(v.chosen as f64));
                        if w::pill_button(ui, t, &clean, Some(Icon::Cleanup), true, false, v.chosen > 0).clicked() {
                            UI.lock().confirm = true;
                        }
                        if pill_glyph(ui, t, "Scan Again", egui_phosphor::bold::ARROW_CLOCKWISE).clicked() {
                            model::scan(ctx, mock);
                        }
                    }
                }
            });
        });
        if v.found > 0 {
            let segs: Vec<StackSeg> = Kind::ALL
                .iter()
                .enumerate()
                .map(|(i, k)| StackSeg { label: k.title(), value: v.size(*k) as f64, color: shade(t, i), hatched: !k.safe_by_default() })
                .collect();
            w::stack_bar(ui, t, &segs, v.found as f64, 30.0);
            let entries: Vec<(Color32, &str, String)> = Kind::ALL
                .iter()
                .enumerate()
                .filter(|(_, k)| v.size(**k) > 0)
                .map(|(i, k)| (shade(t, i), k.title(), fmt::bytes(v.size(*k) as f64)))
                .collect();
            legend(ui, t, &entries);
        }
        ui.add_space(0.0);
    });
}

fn legend(ui: &mut Ui, t: &Theme, entries: &[(Color32, &str, String)]) {
    let width = ui.available_width();
    let p = ui.painter();
    let items: Vec<_> = entries
        .iter()
        .map(|(c, l, v)| {
            let lg = p.layout_no_wrap(l.to_string(), theme::body(12.0), t.ink_soft);
            let vg = p.layout_no_wrap(v.clone(), theme::mono(12.0), t.ink);
            let w = 7.0 + 6.0 + lg.size().x + 6.0 + vg.size().x;
            (*c, lg, vg, w)
        })
        .collect();
    let mut rows = 1;
    let mut x = 0.0;
    for it in &items {
        if x > 0.0 && x + it.3 > width {
            rows += 1;
            x = 0.0;
        }
        x += it.3 + 16.0;
    }
    let (rect, _) = ui.allocate_exact_size(vec2(width, rows as f32 * 18.0 + (rows - 1) as f32 * 6.0), Sense::hover());
    let p = ui.painter();
    let (mut x, mut y) = (rect.left(), rect.top() + 9.0);
    for (c, lg, vg, w) in items {
        if x > rect.left() && x + w > rect.right() {
            x = rect.left();
            y += 24.0;
        }
        p.circle_filled(pos2(x + 3.5, y), 3.5, c);
        let lx = x + 13.0;
        let vx = lx + lg.size().x + 6.0;
        p.galley(pos2(lx, y - lg.size().y / 2.0), lg, t.ink_soft);
        p.galley(pos2(vx, y - vg.size().y / 2.0), vg, t.ink);
        x += w + 16.0;
    }
}

fn pill_glyph(ui: &mut Ui, t: &Theme, label: &str, glyph: &str) -> egui::Response {
    let g = ui.painter().layout_no_wrap(label.to_string(), theme::medium(12.0), t.ink);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 20.0 + 28.0, 30.0), Sense::click());
    let p = ui.painter();
    let dim = if resp.hovered() { 0.85 } else { 1.0 };
    p.rect_filled(rect, 15.0, alpha(t.raised, dim));
    p.rect_stroke(rect, 15.0, Stroke::new(1.0, alpha(t.line, dim)), egui::StrokeKind::Inside);
    p.text(pos2(rect.left() + 21.0, rect.center().y), Align2::CENTER_CENTER, glyph, theme::icon(14.0), t.ink);
    p.text(pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, label, theme::medium(12.0), t.ink);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn banner(ui: &mut Ui, t: &Theme, glyph: &str, title: &str, text: &str, label: &str) -> bool {
    let width = ui.available_width();
    let mut clicked = false;
    Frame::new().fill(alpha(t.warn, 0.14)).corner_radius(RADIUS).inner_margin(Margin::same(16)).show(ui, |ui| {
        ui.set_width(width - 32.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
            ui.painter().text(r.center(), Align2::CENTER_CENTER, glyph, theme::icon(20.0), t.ink);
            let btn_w = ui.painter().layout_no_wrap(label.into(), theme::medium(12.0), t.ink).size().x + 28.0;
            let text_w = (ui.available_width() - btn_w - 24.0).max(120.0);
            ui.vertical(|ui| {
                ui.set_width(text_w);
                ui.spacing_mut().item_spacing.y = 2.0;
                w::text(ui, title, theme::medium(13.0), t.ink);
                ui.label(egui::RichText::new(text).font(theme::body(12.0)).color(t.ink_soft));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                clicked = w::pill_button(ui, t, label, None, true, false, true).clicked();
            });
        });
    });
    clicked
}

fn disk_access_banner(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    if banner(
        ui,
        &t,
        egui_phosphor::bold::LOCK_KEY,
        "Needs Full Disk Access",
        "macOS keeps the Trash from apps until you allow them Full Disk Access. In System Settings, turn on KomtrZ under Full Disk Access.",
        "Open System Settings",
    ) {
        crate::data::open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles");
    }
}

fn admin_banner(ui: &mut Ui, c: &mut Ctx, v: &View) {
    let t = c.t;
    if banner(
        ui,
        &t,
        egui_phosphor::bold::SHIELD_CHECKERED,
        "Needs administrator",
        "Windows keeps update downloads, system temporary files and error reports from apps without administrator rights. Restart KomtrZ as administrator to clean them.",
        "Restart as Administrator",
    ) && !model::restart_elevated()
    {
        c.toast = Some(if v.mock {
            ("KomtrZ shows sample data here, nothing to restart".into(), false)
        } else {
            ("Couldn't restart KomtrZ as administrator".into(), true)
        });
    }
}

fn paint_checkbox(p: &Painter, t: &Theme, r: Rect, state: u8, dim: f32) {
    let on = state > 0;
    p.rect_filled(r, 5.0, alpha(if on { t.selected } else { t.raised }, dim));
    if !on {
        p.rect_stroke(r, 5.0, Stroke::new(1.2, alpha(t.ink_ghost, dim)), egui::StrokeKind::Inside);
    }
    let fg = alpha(t.inverse, dim);
    if state == 2 {
        let at = |x: f32, y: f32| pos2(r.left() + r.width() * x, r.top() + r.height() * y);
        p.add(Shape::line(vec![at(0.27, 0.52), at(0.43, 0.68), at(0.74, 0.34)], Stroke::new(2.0, fg)));
    } else if state == 1 {
        p.rect_filled(Rect::from_center_size(r.center(), vec2(8.0, 2.0)), 1.0, fg);
    }
}

fn paint_tag(p: &Painter, t: &Theme, right: f32, cy: f32, label: &str, warn: bool) -> f32 {
    let (fg, bg) = if warn { (hex(0xB56F00), alpha(t.warn, 0.2)) } else { (t.ink_soft, t.well) };
    let g = p.layout_no_wrap(label.to_string(), theme::mono(11.0), fg);
    let w = g.size().x + 12.0;
    let r = Rect::from_min_size(pos2(right - w, cy - 9.0), vec2(w, 18.0));
    p.rect_filled(r, 4.0, bg);
    p.galley(r.center() - g.size() / 2.0, g, fg);
    w
}

#[allow(clippy::too_many_arguments)]
fn category(ui: &mut Ui, t: &Theme, kind: Kind, list: &[&Item], color: Color32, open: bool, v: &View, acts: &mut Vec<Act>) {
    let total: u64 = list.iter().map(|i| i.size).sum();
    let selectable: Vec<&&Item> = list.iter().filter(|i| i.selectable()).collect();
    let sel = selectable.iter().filter(|i| v.selected.contains(&i.id)).count();
    let state = if sel == 0 {
        0
    } else if sel == selectable.len() {
        2
    } else {
        1
    };
    let width = ui.available_width();
    Frame::new().fill(t.panel).corner_radius(RADIUS).show(ui, |ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 0.0;
        let (rect, resp) = ui.allocate_exact_size(vec2(width, 66.0), Sense::click());
        let inner = rect.shrink(16.0);
        let cy = inner.center().y;
        let p = ui.painter().clone();

        let cb = Rect::from_min_size(pos2(inner.left(), cy - 9.0), vec2(18.0, 18.0));
        let cb_resp = ui.interact(cb.expand(3.0), ui.scope_id().with(("cleanup-all", kind as u8)), Sense::click());
        paint_checkbox(&p, t, cb, state, if selectable.is_empty() { 0.4 } else { 1.0 });
        if cb_resp.clicked() && !selectable.is_empty() {
            let ids = selectable.iter().map(|i| i.id.clone()).collect();
            acts.push(Act::SetAll(ids, sel != selectable.len()));
        }

        let tile = Rect::from_min_size(pos2(cb.right() + 12.0, cy - 15.0), vec2(30.0, 30.0));
        p.rect_filled(tile, 8.0, alpha(color, 0.12));
        p.text(tile.center(), Align2::CENTER_CENTER, kind.icon(), theme::icon(15.0), color);

        let chev = if open { egui_phosphor::bold::CARET_UP } else { egui_phosphor::bold::CARET_DOWN };
        p.text(pos2(inner.right() - 6.0, cy), Align2::CENTER_CENTER, chev, theme::icon(12.0), t.ink_faint);
        let size_right = inner.right() - 12.0 - 12.0;
        let size_g = p.layout_no_wrap(fmt::bytes(total as f64), theme::mono(17.0), t.ink);
        let size_w = size_g.size().x.max(80.0);
        p.galley(pos2(size_right - size_g.size().x, cy - size_g.size().y / 2.0), size_g, t.ink);
        let tag_w = paint_tag(&p, t, size_right - size_w - 12.0, cy, &format!("{} ITEMS", list.len()), false);

        let tx = tile.right() + 12.0;
        let max = (size_right - size_w - 12.0 - tag_w - 12.0 - tx).max(40.0);
        let title = p.layout_no_wrap(fit(&p, kind.title(), &theme::medium(13.0), max, false), theme::medium(13.0), t.ink);
        let detail = p.layout_no_wrap(fit(&p, kind.detail(), &theme::body(12.0), max, false), theme::body(12.0), t.ink_faint);
        let th = title.size().y + 2.0 + detail.size().y;
        let top = cy - th / 2.0;
        let dy = title.size().y + 2.0;
        p.galley(pos2(tx, top), title, t.ink);
        p.galley(pos2(tx, top + dy), detail, t.ink_faint);

        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !cb_resp.clicked() {
            acts.push(Act::Expand(kind));
        }

        if open {
            for item in list {
                item_row(ui, t, item, total, color, v, acts);
            }
            ui.add_space(12.0);
        }
    });
}

fn item_row(ui: &mut Ui, t: &Theme, item: &Item, total: u64, color: Color32, v: &View, acts: &mut Vec<Act>) {
    let width = ui.available_width();
    let (outer, _) = ui.allocate_exact_size(vec2(width, 44.0), Sense::hover());
    let rect = outer.shrink2(vec2(12.0, 0.0));
    let resp = ui.interact(rect, ui.scope_id().with(("cleanup-row", &item.id)), Sense::click());
    let p = ui.painter().clone();
    if resp.hovered() {
        p.rect_filled(rect, 9.0, alpha(t.raised, 0.55));
    }
    let inner = rect.shrink2(vec2(10.0, 0.0));
    let cy = inner.center().y;
    let disabled = !item.selectable();
    let on = v.selected.contains(&item.id);

    let cb = Rect::from_min_size(pos2(inner.left(), cy - 9.0), vec2(18.0, 18.0));
    paint_checkbox(&p, t, cb, if on { 2 } else { 0 }, if disabled { 0.4 } else { 1.0 });
    let cb_resp = ui.interact(cb.expand(3.0), ui.scope_id().with(("cleanup-cb", &item.id)), Sense::click());
    if cb_resp.clicked() && !disabled {
        acts.push(Act::Toggle(item.id.clone()));
    }

    let mut x = inner.right();
    let size_g = p.layout_no_wrap(fmt::bytes(item.size as f64), theme::mono(12.0), t.ink);
    p.galley(pos2(x - size_g.size().x, cy - size_g.size().y / 2.0), size_g, t.ink);
    x -= 76.0 + 12.0;
    let bar = Rect::from_min_size(pos2(x - 80.0, cy - 2.0), vec2(80.0, 4.0));
    p.rect_filled(bar, 2.0, alpha(t.ink_ghost, 0.5));
    let fw = (80.0 * item.size as f32 / total.max(1) as f32).max(2.0);
    p.rect_filled(Rect::from_min_size(bar.min, vec2(fw, 4.0)), 2.0, color);
    x -= 80.0 + 12.0;
    if let Some(m) = item.modified {
        p.text(pos2(x, cy), Align2::RIGHT_CENTER, ago(m), theme::mono(11.0), t.ink_faint);
        x -= 90.0 + 12.0;
    }
    if item.denied {
        let tag = if MAC && !item.needs_admin { "NEEDS FULL DISK ACCESS" } else { "NEEDS ADMINISTRATOR" };
        x -= paint_tag(&p, t, x, cy, tag, true) + 12.0;
    }
    if let Some(b) = &item.blocked_by {
        x -= paint_tag(&p, t, x, cy, &format!("QUIT {} TO CLEAN", b.to_uppercase()), true) + 12.0;
    }

    let tx = cb.right() + 12.0;
    let max = (x - tx).max(40.0);
    let name = p.layout_no_wrap(fit(&p, &item.name, &theme::body(13.0), max, false), theme::body(13.0), t.ink);
    let shown = model::display_path(&item.path, &v.roots);
    let path = p.layout_no_wrap(fit(&p, &shown, &theme::mono(11.0), max, true), theme::mono(11.0), t.ink_faint);
    let th = name.size().y + 2.0 + path.size().y;
    let top = cy - th / 2.0;
    let dy = name.size().y + 2.0;
    p.galley(pos2(tx, top), name, t.ink);
    p.galley(pos2(tx, top + dy), path, t.ink_faint);

    resp.context_menu(|ui| {
        if ui.button(if MAC { "Show in Finder" } else { "Show in File Explorer" }).clicked() {
            acts.push(Act::Reveal(item.clone()));
            ui.close();
        }
        if ui.button("Copy Path").clicked() {
            acts.push(Act::Copy(item.path.clone()));
            ui.close();
        }
    });
}

fn confirm_modal(ui: &mut Ui, t: &Theme, v: &View, ctx: &egui::Context) {
    if !UI.lock().confirm {
        return;
    }
    let mut close = false;
    let kinds: HashSet<Kind> = v.items.iter().filter(|i| v.selected.contains(&i.id)).map(|i| i.kind).collect();
    let mut lines = vec![if MAC {
        "The files are deleted, not moved to the Trash. Apps make their caches again as they need them."
    } else {
        "The files are deleted, not moved to the Recycle Bin. Apps make their caches again as they need them."
    }];
    lines.extend(Kind::ALL.iter().filter(|k| kinds.contains(k)).filter_map(|k| k.note()));
    let modal = egui::Modal::new(egui::Id::unique("cleanup-confirm"))
        .frame(Frame::new().fill(t.raised).corner_radius(14.0).inner_margin(Margin::same(22)));
    modal.show(ctx, |ui| {
        ui.set_width(380.0);
        ui.spacing_mut().item_spacing.y = 10.0;
        w::text(ui, format!("Clean {}?", fmt::bytes(v.chosen as f64)), theme::semibold(16.0), t.ink);
        ui.label(egui::RichText::new(lines.join("\n\n")).font(theme::body(13.0)).color(t.ink_soft));
        ui.add_space(6.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if w::pill_button(ui, t, "Clean", None, true, true, v.chosen > 0 && !v.busy).clicked() {
                model::clean(ctx);
                close = true;
            }
            if w::pill_button(ui, t, "Cancel", None, false, false, true).clicked() {
                close = true;
            }
        });
    });
    if close || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        UI.lock().confirm = false;
    }
}
