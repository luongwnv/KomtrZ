use super::Ctx;
use crate::features::apps::{self as model, InstalledApp, MAC, Source, Update};
use crate::fmt;
use crate::theme::{self, Theme, alpha};
use crate::widgets::{self as w, Tone};
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align, Align2, Color32, CursorIcon, FontId, Frame, Galley, Layout, Margin, Painter, Pos2, Rect, RichText, Sense, Stroke, TextureHandle,
    Ui, UiBuilder, pos2, vec2,
};
use egui_phosphor::bold as ph;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Apps,
    Updates,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Sort {
    #[default]
    Name,
    Size,
    Opened,
}

#[derive(Default)]
struct State {
    tab: Tab,
    query: String,
    sort: Sort,
    confirm: Option<InstalledApp>,
}

enum Action {
    Open(InstalledApp),
    Reveal(String),
    OpenFolder(String),
    Copy(String),
    Uninstall(InstalledApp),
    Update(Update),
    ShowInApps(String),
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(Default::default)
}

const ROW_H: f32 = 56.0;

pub fn show(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let ctx = ui.ctx().clone();
    model::load_all(&ctx, c.source == "Mock" || !cfg!(any(windows, target_os = "macos")));
    if let Some(toast) = model::take_toast() {
        c.toast = Some(toast);
    }
    let (apps, updates, loading_apps, loading_updates, checked, winget, busy) = {
        let m = model::model();
        (m.apps.clone(), m.updates.clone(), m.loading_apps, m.loading_updates, m.updates_checked, m.winget, m.busy.clone())
    };
    let mut st = state().lock();
    let mut actions: Vec<Action> = vec![];

    ui.spacing_mut().item_spacing = vec2(10.0, 0.0);
    ui.horizontal(|ui| {
        let a = format!("Apps {}", apps.len());
        let u = format!("Updates {}", updates.len());
        w::pill_picker(ui, &t, &mut st.tab, &[(Tab::Apps, a.as_str()), (Tab::Updates, u.as_str())], false);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let width = ui.available_width().clamp(140.0, 240.0);
            ui.allocate_ui_with_layout(vec2(width, 32.0), Layout::left_to_right(Align::Center), |ui| {
                w::search_field(ui, &t, &mut st.query, "Search apps", width - 22.0);
            });
        });
    });
    ui.add_space(10.0);
    let width = ui.available_width();
    ui.allocate_ui_with_layout(vec2(width, 34.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_height(34.0);
        if st.tab == Tab::Apps {
            w::pill_picker(ui, &t, &mut st.sort, &[(Sort::Name, "Name"), (Sort::Size, "Size"), (Sort::Opened, "Last Opened")], true);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if st.tab != Tab::Updates || !winget {
                return;
            }
            if !updates.is_empty() && pill(ui, &t, "Update All", None, true, !busy.contains_key("all")).clicked() {
                model::upgrade(&ctx, None);
            }
            let label = if loading_updates { "Checking…" } else { "Check for Updates" };
            if pill(ui, &t, label, Some(ph::ARROW_CLOCKWISE), false, !loading_updates).clicked() {
                model::check_updates(&ctx);
            }
        });
    });
    ui.add_space(12.0);

    let q = st.query.trim().to_lowercase();
    let tab = st.tab;
    let sort = st.sort;
    let body = |ui: &mut Ui, actions: &mut Vec<Action>| {
        ui.spacing_mut().item_spacing.y = 6.0;
        match tab {
            Tab::Apps => apps_list(ui, &t, &apps, &busy, loading_apps, &q, sort, actions),
            Tab::Updates => updates_list(ui, &t, &updates, &busy, loading_updates, checked, winget, &q, actions),
        }
        ui.add_space(20.0);
    };
    let h = ui.available_height();
    if h.is_finite() && h < 1e5 {
        egui::ScrollArea::vertical().id_salt("apps-list").auto_shrink([false, false]).show(ui, |ui| body(ui, &mut actions));
    } else {
        body(ui, &mut actions);
    }

    for a in actions {
        match a {
            Action::Open(app) => model::open(&app),
            Action::Reveal(p) => model::reveal(&p),
            Action::OpenFolder(p) => model::open_folder(&p),
            Action::Copy(s) => ctx.copy_text(s),
            Action::Uninstall(app) => st.confirm = Some(app),
            Action::Update(u) => model::upgrade(&ctx, Some(u)),
            Action::ShowInApps(name) => {
                st.tab = Tab::Apps;
                st.query = name;
            }
        }
    }

    if let Some(app) = st.confirm.clone() {
        let mut close = false;
        let modal = egui::Modal::new(egui::Id::unique("apps-uninstall"))
            .frame(Frame::new().fill(t.raised).corner_radius(14.0).inner_margin(Margin::same(22)));
        modal.show(&ctx, |ui| {
            ui.set_width(380.0);
            ui.spacing_mut().item_spacing.y = 10.0;
            w::text(ui, format!("Uninstall \u{201C}{}\u{201D}?", app.name), theme::semibold(16.0), t.ink);
            let msg = if app.to_trash() {
                "It's moved to the Trash; if it's open, it quits first. Its settings and data stay. You can put it back from the Trash."
                    .into()
            } else if MAC {
                format!("Homebrew uninstalls the cask {} and deletes {}. Its settings and data stay.", app.uninstall, app.name)
            } else if app.packaged() {
                "Windows removes the app and the data it keeps for you. If it's open, it quits first.".into()
            } else {
                "Its own uninstaller opens and removes it. Its settings and data stay.".to_string()
            };
            ui.label(RichText::new(msg).font(theme::body(13.0)).color(t.ink_soft));
            ui.add_space(6.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if app.to_trash() { "Move to Trash" } else { "Uninstall" };
                if w::pill_button(ui, &t, label, None, true, true, true).clicked() {
                    model::uninstall(&ctx, app.clone());
                    close = true;
                }
                if w::pill_button(ui, &t, "Cancel", None, false, false, true).clicked() {
                    close = true;
                }
            });
        });
        if close || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            st.confirm = None;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apps_list(
    ui: &mut Ui,
    t: &Theme,
    apps: &[InstalledApp],
    busy: &HashMap<String, String>,
    loading: bool,
    q: &str,
    sort: Sort,
    actions: &mut Vec<Action>,
) {
    let mut list: Vec<&InstalledApp> = apps
        .iter()
        .filter(|a| {
            q.is_empty()
                || a.name.to_lowercase().contains(q)
                || a.ident.to_lowercase().contains(q)
                || a.publisher.to_lowercase().contains(q)
        })
        .collect();
    match sort {
        Sort::Name => list.sort_by_key(|a| a.name.to_lowercase()),
        Sort::Size => list.sort_by_key(|a| std::cmp::Reverse(a.size.unwrap_or(0))),
        Sort::Opened => list.sort_by_key(|a| std::cmp::Reverse(a.last_opened.unwrap_or(0))),
    }
    let total: u64 = apps.iter().filter_map(|a| a.size).sum();
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        w::text(ui, format!("{} apps / {} in all", list.len(), fmt::bytes(total as f64)), theme::body(12.0), t.ink_faint);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(4.0);
            let r = ui.add(
                egui::Label::new(
                    RichText::new(if MAC { "Show Updates in App Store" } else { "Show Updates in Microsoft Store" })
                        .font(theme::body(12.0))
                        .color(t.ink_soft),
                )
                .sense(Sense::click()),
            );
            if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                model::open_store_updates();
            }
        });
    });
    if loading && apps.is_empty() {
        empty_state(ui, t, ph::STACK, "Reading what is installed", "");
    }
    for app in list {
        app_row(ui, t, app, busy.get(&app.id), actions);
    }
}

fn app_row(ui: &mut Ui, t: &Theme, app: &InstalledApp, busy: Option<&String>, actions: &mut Vec<Action>) {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::click());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter().clone();
    p.rect_filled(rect, 14.0, t.panel);
    let cy = rect.center().y;
    let icon = Rect::from_min_size(pos2(rect.left() + 14.0, cy - 18.0), vec2(36.0, 36.0));
    draw_icon(ui, t, app, icon);

    let mut right = rect.right() - 14.0;
    match busy {
        Some(label) => right = busy_indicator(ui, t, label, right, cy),
        None => {
            let mr = Rect::from_center_size(pos2(right - 17.0, cy), vec2(34.0, 30.0));
            let mresp = dots(ui, t, mr, ("app-menu", &app.id));
            egui::Popup::menu(&mresp).show(|ui| app_menu(ui, t, app, true, actions));
            right = mr.left();
        }
    }
    right -= 14.0;
    let size = app.size.map(|s| fmt::bytes(s as f64)).unwrap_or_else(|| "Measuring".into());
    let opened = format!("Opened {}", model::ago(app.last_opened).to_lowercase());
    let top = cy - 16.5;
    let a = p.text(pos2(right, top), Align2::RIGHT_TOP, size, theme::mono(12.0), t.ink);
    let b = p.text(pos2(right, top + 18.0), Align2::RIGHT_TOP, opened, theme::body(12.0), t.ink_faint);
    let trailing = a.left().min(b.left()) - 14.0;

    let x0 = icon.right() + 14.0;
    let max = (trailing - x0).max(40.0);
    let top = cy - 18.5;
    let name = clipped(&p, &app.name, theme::medium(13.0), t.ink, max);
    let nw = name.size().x;
    p.galley(pos2(x0, top), name, t.ink);
    if !app.version.is_empty() && nw + 30.0 < max {
        let v = clipped(&p, &app.version, theme::body(12.0), t.ink_faint, max - nw - 6.0);
        p.galley(pos2(x0 + nw + 6.0, top + 1.5), v, t.ink_faint);
    }
    let ty = top + 19.0;
    let mut x = x0;
    let src_tone = match app.source {
        Source::Store => Tone::Dark,
        Source::Homebrew => Tone::Good,
        Source::System | Source::Direct => Tone::Neutral,
    };
    x += tag_at(&p, t, pos2(x, ty), &app.source.label().to_uppercase(), src_tone, Some(82.0)) + 6.0;
    let arch_tone = if model::arch_warn(&app.arch) { Tone::Warn } else { Tone::Neutral };
    x += tag_at(&p, t, pos2(x, ty), &app.arch.to_uppercase(), arch_tone, Some(110.0)) + 6.0;
    if trailing - x > 20.0 {
        let id = clipped(&p, &app.ident, FontId::monospace(11.0), t.ink_faint, trailing - x);
        let h = id.size().y;
        p.galley(pos2(x, ty + 9.0 - h / 2.0), id, t.ink_faint);
    }

    let resp = resp.on_hover_ui_at_pointer(|ui| details(ui, t, app));
    resp.context_menu(|ui| app_menu(ui, t, app, false, actions));
}

fn details(ui: &mut Ui, t: &Theme, app: &InstalledApp) {
    ui.set_max_width(360.0);
    ui.spacing_mut().item_spacing.y = 3.0;
    let line = |ui: &mut Ui, k: &str, v: &str| {
        if !v.is_empty() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(k).font(theme::body(12.0)).color(t.ink_faint));
                ui.label(RichText::new(v).font(theme::body(12.0)).color(t.ink));
            });
        }
    };
    line(ui, "Publisher", &app.publisher);
    line(ui, "Version", &app.version);
    if let Some(d) = app.installed {
        line(ui, "Installed", &model::ago(Some(d)));
    }
    line(ui, "Location", &app.location);
}

fn app_menu(ui: &mut Ui, t: &Theme, app: &InstalledApp, full: bool, actions: &mut Vec<Action>) {
    ui.set_min_width(190.0);
    let item = |ui: &mut Ui, label: &str, enabled: bool| {
        ui.add_enabled(enabled, egui::Button::new(RichText::new(label).font(theme::body(13.0)))).clicked()
    };
    if item(ui, "Open", !app.launch.is_empty()) {
        actions.push(Action::Open(app.clone()));
    }
    let reveal = if !app.launch.is_empty() && !app.packaged() { app.launch.clone() } else { app.location.clone() };
    if item(ui, if MAC { "Show in Finder" } else { "Show in File Explorer" }, !reveal.is_empty()) {
        actions.push(Action::Reveal(reveal));
    }
    if full {
        if MAC {
            if item(ui, "Show Package Contents", !app.location.is_empty()) {
                actions.push(Action::OpenFolder(format!("{}/Contents", app.location)));
            }
        } else if item(ui, "Open Install Folder", !app.location.is_empty()) {
            actions.push(Action::Reveal(app.location.clone()));
        }
        if item(ui, if MAC { "Copy Bundle Identifier" } else { "Copy Identifier" }, !app.ident.is_empty()) {
            actions.push(Action::Copy(app.ident.clone()));
        }
        ui.separator();
    }
    let can = app.source != Source::System;
    let label = RichText::new("Uninstall…").font(theme::body(13.0)).color(if full && can { t.danger } else { t.ink });
    if ui.add_enabled(can, egui::Button::new(label)).clicked() {
        actions.push(Action::Uninstall(app.clone()));
    }
}

#[allow(clippy::too_many_arguments)]
fn updates_list(
    ui: &mut Ui,
    t: &Theme,
    updates: &[Update],
    busy: &HashMap<String, String>,
    loading: bool,
    checked: Option<u64>,
    winget: bool,
    q: &str,
    actions: &mut Vec<Action>,
) {
    if !winget {
        if MAC {
            empty_state(
                ui,
                t,
                ph::PACKAGE,
                "Homebrew Is Not Available",
                "Homebrew installs the command line tools and the apps that macOS leaves out.",
            );
        } else {
            empty_state(
                ui,
                t,
                ph::PACKAGE,
                "winget Is Not Available",
                "Install App Installer from the Microsoft Store to check for updates.",
            );
        }
        return;
    }
    if updates.is_empty() {
        let title = if loading { "Checking for Updates" } else { "Everything Is Up to Date" };
        let detail = checked.map(|c| format!("Checked {}.", model::ago(Some(c)).to_lowercase())).unwrap_or_default();
        empty_state(ui, t, ph::SEAL_CHECK, title, &detail);
    }
    for u in updates.iter().filter(|u| q.is_empty() || u.name.to_lowercase().contains(q) || u.id.to_lowercase().contains(q)) {
        update_row(ui, t, u, busy.get(&u.id), actions);
    }
}

fn update_row(ui: &mut Ui, t: &Theme, u: &Update, busy: Option<&String>, actions: &mut Vec<Action>) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let p = ui.painter().clone();
    p.rect_filled(rect, 14.0, t.panel);
    let cy = rect.center().y;
    let icon = Rect::from_min_size(pos2(rect.left() + 14.0, cy - 18.0), vec2(36.0, 36.0));
    p.rect_filled(icon, 10.0, t.well);
    p.text(icon.center(), Align2::CENTER_CENTER, ph::PACKAGE, theme::icon(16.0), t.ink);

    let mut right = rect.right() - 14.0;
    match busy {
        Some(label) => right = busy_indicator(ui, t, label, right, cy),
        None => {
            let mr = Rect::from_center_size(pos2(right - 17.0, cy), vec2(34.0, 30.0));
            let mresp = dots(ui, t, mr, ("update-menu", &u.id));
            egui::Popup::menu(&mresp).show(|ui| {
                ui.set_min_width(170.0);
                if ui.button(RichText::new("Copy Identifier").font(theme::body(13.0))).clicked() {
                    actions.push(Action::Copy(u.id.clone()));
                }
                if ui.button(RichText::new("Show in Apps").font(theme::body(13.0))).clicked() {
                    actions.push(Action::ShowInApps(u.name.clone()));
                }
            });
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(Rect::from_min_max(pos2(rect.left(), rect.top()), pos2(mr.left() - 14.0, rect.bottom())))
                    .layout(Layout::right_to_left(Align::Center)),
            );
            let r = pill(&mut child, t, "Update", None, true, true);
            if r.clicked() {
                actions.push(Action::Update(u.clone()));
            }
            right = r.rect.left();
        }
    }
    let max = (right - 14.0 - (icon.right() + 14.0)).max(40.0);
    let x0 = icon.right() + 14.0;
    let top = cy - 17.0;
    let name = clipped(&p, &u.name, theme::medium(13.0), t.ink, max);
    let mut x = x0 + name.size().x + 6.0;
    p.galley(pos2(x0, top), name, t.ink);
    let v = p.layout_no_wrap(u.installed.clone(), theme::body(12.0), t.ink_faint);
    if x + v.size().x < x0 + max {
        let vw = v.size().x;
        p.galley(pos2(x, top + 1.5), v, t.ink_faint);
        x += vw + 6.0;
    }
    let label = format!("UPDATE TO {}", u.available.to_uppercase());
    let g = p.layout_no_wrap(label.clone(), theme::mono(11.0), t.ink);
    if x + g.size().x + 12.0 < x0 + max {
        tag_at(&p, t, pos2(x, top - 0.5), &label, Tone::Good, None);
    }
    let desc = if !u.desc.is_empty() {
        u.desc.clone()
    } else if u.source.is_empty() {
        u.id.clone()
    } else {
        format!("{} from {}", u.id, u.source)
    };
    let d = clipped(&p, &desc, theme::body(12.0), t.ink_soft, max);
    p.galley(pos2(x0, top + 20.0), d, t.ink_soft);
}

fn busy_indicator(ui: &mut Ui, t: &Theme, label: &str, right: f32, cy: f32) -> f32 {
    let p = ui.painter();
    let r = p.text(pos2(right, cy), Align2::RIGHT_CENTER, label, theme::body(12.0), t.ink_soft);
    let sr = Rect::from_center_size(pos2(r.left() - 14.0 - 8.0, cy), vec2(16.0, 16.0));
    egui::Spinner::new().size(16.0).color(t.ink_soft).paint_at(ui, sr);
    sr.left()
}

fn dots(ui: &mut Ui, t: &Theme, rect: Rect, id: impl egui::AsIdSalt) -> egui::Response {
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let c = Rect::from_center_size(rect.center(), vec2(30.0, 30.0));
    if resp.hovered() || egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp)) {
        ui.painter().circle_filled(c.center(), 15.0, t.well);
    }
    ui.painter().text(c.center(), Align2::CENTER_CENTER, ph::DOTS_THREE, theme::icon(20.0), t.accent);
    resp
}

fn pill(ui: &mut Ui, t: &Theme, label: &str, glyph: Option<&str>, prominent: bool, enabled: bool) -> egui::Response {
    let g = ui.painter().layout_no_wrap(label.to_string(), theme::medium(12.0), t.ink);
    let icon_w = if glyph.is_some() { 20.0 } else { 0.0 };
    let (rect, resp) =
        ui.allocate_exact_size(vec2(g.size().x + icon_w + 28.0, 30.0), if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    let (fg, bg) = if prominent { (t.inverse, t.selected) } else { (t.ink, t.raised) };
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
    if let Some(gl) = glyph {
        p.text(pos2(x + 7.0, rect.center().y), Align2::CENTER_CENTER, gl, theme::icon(14.0), alpha(fg, dim));
        x += icon_w;
    }
    p.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, label, theme::medium(12.0), alpha(fg, dim));
    if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
}

fn tag_at(p: &Painter, t: &Theme, at: Pos2, label: &str, tone: Tone, width: Option<f32>) -> f32 {
    let (fg, bg) = match tone {
        Tone::Neutral => (t.ink_soft, t.well),
        Tone::Good => (t.accent_deep, alpha(t.accent, 0.16)),
        Tone::Warn => (theme::hex(0xB56F00), alpha(t.warn, 0.2)),
        Tone::Bad => (t.danger, alpha(t.danger, 0.14)),
        Tone::Dark => (t.inverse, t.selected),
    };
    let g = p.layout_no_wrap(label.to_string(), theme::mono(11.0), fg);
    let w = width.unwrap_or(g.size().x + 12.0).max(g.size().x + 12.0);
    let r = Rect::from_min_size(at, vec2(w, 18.0));
    p.rect_filled(r, 4.0, bg);
    p.galley(r.center() - g.size() / 2.0, g, fg);
    w
}

fn clipped(p: &Painter, text: &str, font: FontId, color: Color32, max: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = TextWrapping { max_width: max.max(1.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    p.layout_job(job)
}

fn empty_state(ui: &mut Ui, t: &Theme, glyph: &str, title: &str, detail: &str) {
    let width = ui.available_width();
    ui.allocate_ui_with_layout(vec2(width, 160.0), Layout::top_down(Align::Center).with_main_align(Align::Center), |ui| {
        ui.set_min_size(vec2(width, 160.0));
        ui.spacing_mut().item_spacing.y = 10.0;
        ui.label(RichText::new(glyph).font(theme::icon(26.0)).color(t.ink_faint));
        ui.label(RichText::new(title).font(theme::medium(13.0)).color(t.ink));
        if !detail.is_empty() {
            ui.set_max_width(360.0);
            ui.label(RichText::new(detail).font(theme::body(12.0)).color(t.ink_soft));
        }
    });
}

fn draw_icon(ui: &mut Ui, t: &Theme, app: &InstalledApp, rect: Rect) {
    if !app.logo.is_empty()
        && let Some(tex) = logo(ui.ctx(), &app.logo)
    {
        egui::Image::new((tex.id(), rect.size())).paint_at(ui, rect);
        return;
    }
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    w::avatar(&mut child, t, &app.name, &app.icon, rect.width());
}

fn logo(ctx: &egui::Context, path: &str) -> Option<TextureHandle> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<TextureHandle>>>> = OnceLock::new();
    let mut cache = CACHE.get_or_init(Default::default).lock();
    if let Some(t) = cache.get(path) {
        return t.clone();
    }
    let tex = image::open(path).ok().map(|img| {
        let img = img.to_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        let ci = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
        ctx.load_texture(format!("logo:{path}"), ci, egui::TextureOptions::LINEAR)
    });
    cache.insert(path.to_string(), tex.clone());
    tex
}
