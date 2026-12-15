use super::Ctx;
use crate::features::bandwidth::{self as bw, Access, Bandwidth, LIMIT_STEPS, Rule};
use crate::fmt;
use crate::icons::Icon;
use crate::theme::{self, Theme, alpha};
use crate::widgets::{self as w, Tone, icon_glyph};
use egui::{
    Align, Align2, Color32, CursorIcon, Frame, Id, Layout, Margin, Popup, PopupCloseBehavior, Rect, RichText, Sense, Stroke, Ui, UiBuilder,
    pos2, vec2,
};
use egui_phosphor::bold as ph;
use std::cell::{Cell, RefCell};

const LIMIT_W: f32 = 128.0;
const ACCESS_W: f32 = 158.0;
const RATE_W: f32 = 86.0;
const COL_GAP: f32 = 12.0;

struct Item {
    key: String,
    name: String,
    exe: String,
    in_rate: f64,
    out_rate: f64,
    rule: Option<Rule>,
}

pub fn show(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let state = bw::attach(ui.ctx(), &c.f);
    let mut s = state.lock();
    if let Some(n) = s.take_notice() {
        c.toast = Some(n);
    }
    if s.busy || s.installing {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
    }

    {
        let count = s.active_rules().count();
        let mut trailing = Vec::new();
        if s.enabled {
            let (label, tone) = if s.paused {
                ("PAUSED", Tone::Warn)
            } else if s.active_rules().next().is_some() {
                ("ACTIVE", Tone::Good)
            } else {
                ("IDLE", Tone::Neutral)
            };
            trailing.push(super::StickyBit::Tag(label.into(), tone));
        }
        c.sticky = Some(super::Sticky::hero("Apps with a rule", count.to_string(), count_tail(count), trailing));
    }
    hero(ui, &t, &mut s);
    if !s.enabled {
        setup(ui, &t, &mut s);
    }
    let (rx, tx) = (c.f.s.net.rx_rate, c.f.s.net.tx_rate);
    w::row(ui, 234.0, &[1.0, 1.0], |i, ui| match i {
        0 => whole_machine(ui, &t, &mut s, rx, tx),
        _ => summary(ui, &t, &s),
    });
    apps(ui, &t, &mut s);
}

fn count_tail(n: usize) -> &'static str {
    if n == 1 { " app" } else { " apps" }
}

fn status_line(s: &Bandwidth) -> String {
    if !s.enabled {
        return "Bandwidth control is off".into();
    }
    if s.paused {
        return "Limits are paused".into();
    }
    if s.busy {
        return "Applying rules".into();
    }
    if s.out_of_sync() {
        return "Changes are not applied yet".into();
    }
    let m = s.caps.machine;
    let mut parts = vec![];
    if s.global_down > 0 {
        parts.push(format!("{m} download {}", fmt::rate(s.global_down as f64)));
    }
    if s.global_up > 0 {
        parts.push(format!("{m} upload {}", fmt::rate(s.global_up as f64)));
    }
    parts.push(format!("{} connections watched", s.watched));
    parts.join(" / ")
}

fn hero(ui: &mut Ui, t: &Theme, s: &mut Bandwidth) {
    let count = s.active_rules().count();
    let status = status_line(s);
    ui.add_space(6.0);
    super::hero(ui, t, "Apps with a rule", &count.to_string(), count_tail(count), 72.0, Some(&status), |ui| {
        if !s.enabled {
            return;
        }
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if pill(ui, t, "Turn Off", Some(ph::POWER), false, false, !s.busy).clicked() {
                s.turn_off();
            }
            if s.has_limits() {
                if pill(ui, t, "Remove All Rules", Some(ph::TRASH), false, true, true).clicked() {
                    s.remove_all();
                }
                let (label, glyph) = if s.paused { ("Resume Limits", ph::PLAY) } else { ("Pause Limits", ph::PAUSE) };
                if pill(ui, t, label, Some(glyph), false, false, true).clicked() {
                    let p = !s.paused;
                    s.set_paused(p);
                }
            }
            if s.out_of_sync() && pill(ui, t, "Apply Now", Some(ph::ARROW_CLOCKWISE), false, false, true).clicked() {
                s.apply_now();
            }
            let (text, tone) = if s.paused {
                ("PAUSED", Tone::Warn)
            } else if s.has_limits() {
                ("ACTIVE", Tone::Good)
            } else {
                ("IDLE", Tone::Neutral)
            };
            w::tag(ui, t, text, tone, Some(64.0));
        });
    });
    ui.add_space(6.0);
}

fn setup(ui: &mut Ui, t: &Theme, s: &mut Bandwidth) {
    let width = ui.available_width();
    Frame::new().fill(t.panel).corner_radius(theme::RADIUS).inner_margin(Margin::same(16)).show(ui, |ui| {
        ui.set_width(width - 32.0);
        ui.spacing_mut().item_spacing.y = 10.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            let (r, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
            ui.painter().rect_filled(r, 12.0, t.raised);
            icon_glyph(ui.painter(), r.center(), Icon::Bandwidth, 26.0, t.ink);
            let label = if s.installing { "Turning On" } else { "Turn On" };
            let button_w = pill_width(ui, label, true) + 16.0;
            ui.allocate_ui_with_layout(vec2(ui.available_width() - button_w, 48.0), Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                w::text(ui, "Turn on bandwidth control", theme::medium(13.0), t.ink);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "KomtrZ limits upload with Windows Policy-based QoS and blocks apps with Windows Firewall rules. \
                             Windows asks for permission each time the rules change. Rules stay in place until you remove them or turn this off.",
                        )
                        .font(theme::body(12.0))
                        .color(t.ink_soft),
                    )
                    .wrap(),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if pill(ui, t, label, Some(ph::SHIELD_CHECK), true, false, !s.installing).clicked() {
                    s.turn_on();
                }
            });
        });
        if let Some(e) = &s.last_error {
            ui.add(egui::Label::new(RichText::new(e).font(theme::body(12.0)).color(t.danger)).wrap());
        }
    });
}

fn limit_options(none: &str) -> Vec<(u64, String)> {
    LIMIT_STEPS.iter().map(|v| (*v, if *v == 0 { none.to_string() } else { fmt::rate(*v as f64) })).collect()
}

fn access_options() -> Vec<(Access, String)> {
    vec![
        (Access::Allowed, "Allowed".into()),
        (Access::Internet, "Block internet".into()),
        (Access::Local, "Block local network".into()),
        (Access::All, "Block all".into()),
    ]
}

const NO_DOWNLOAD: &str = "Windows can only limit upload. Download limits need a network driver.";

fn whole_machine(ui: &mut Ui, t: &Theme, s: &mut Bandwidth, rx: f64, tx: f64) {
    let title = format!("Whole {}", s.caps.machine);
    let subtitle = if s.caps.download_limits {
        "Caps all internet traffic, on top of each app's own limit"
    } else {
        "Caps upload for apps without their own limit"
    };
    w::card(ui, t, &title, Some(subtitle), true, |ui| {
        ui.spacing_mut().item_spacing.y = 14.0;
        let opts = limit_options("No limit");
        let (mut down, mut up) = (s.global_down, s.global_up);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            limit_row(ui, t, "Download limit", |ui| {
                if s.caps.download_limits {
                    if let Some(v) = dropdown(ui, t, Id::unique("bw-global-down"), &down, &opts, LIMIT_W) {
                        down = v;
                    }
                } else {
                    unavailable(ui, t, LIMIT_W, NO_DOWNLOAD);
                }
            });
            limit_row(ui, t, "Upload limit", |ui| {
                if let Some(v) = dropdown(ui, t, Id::unique("bw-global-up"), &up, &opts, LIMIT_W) {
                    up = v;
                }
            });
        });
        if (down, up) != (s.global_down, s.global_up) {
            s.set_global(down, up);
        }
        let (dn, du) = fmt::rate_parts(rx);
        let (un, uu) = fmt::rate_parts(tx);
        stat_pair(ui, t, [("Download now", &dn, &du), ("Upload now", &un, &uu)]);
    });
}

fn limit_row(ui: &mut Ui, t: &Theme, label: &str, control: impl FnOnce(&mut Ui)) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 46.0), Sense::hover());
    ui.painter().text(pos2(rect.left(), rect.center().y), Align2::LEFT_CENTER, label, theme::body(12.0), t.ink_soft);
    ui.painter().rect_filled(Rect::from_min_max(pos2(rect.left(), rect.bottom() - 1.0), rect.max), 0.0, t.line_soft);
    let cell = Rect::from_min_size(pos2(rect.right() - LIMIT_W, rect.center().y - 17.0), vec2(LIMIT_W, 34.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(cell).layout(Layout::left_to_right(Align::Center)));
    control(&mut child);
}

fn stat_pair(ui: &mut Ui, t: &Theme, cells: [(&str, &str, &str); 2]) {
    let width = ui.available_width();
    let cw = (width - 24.0) / 2.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 24.0;
        for (label, value, unit) in cells {
            ui.allocate_ui_with_layout(vec2(cw, 60.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(cw);
                ui.spacing_mut().item_spacing.y = 8.0;
                w::text(ui, label, theme::body(12.0), t.ink_soft);
                w::value_unit(ui, t, value, unit, 22.0, t.primary);
            });
        }
    });
}

fn summary(ui: &mut Ui, t: &Theme, s: &Bandwidth) {
    let limited = s.active_rules().filter(|r| r.limited()).count();
    let blocked = s.active_rules().filter(|r| r.block != Access::Allowed).count();
    let online = s.usage.values().filter(|u| u.in_rate + u.out_rate > 0.0 || (!s.measured && u.conns > 0)).count();
    let unit = |n: usize| if n == 1 { "app" } else { "apps" };
    w::card(ui, t, "Rules", Some("Set a limit or block access on any app below"), true, |ui| {
        ui.spacing_mut().item_spacing.y = 14.0;
        stat_pair(ui, t, [("Limited", &limited.to_string(), unit(limited)), ("Blocked", &blocked.to_string(), unit(blocked))]);
        stat_pair(ui, t, [("Connections watched", &s.watched.to_string(), ""), ("Apps on the network", &online.to_string(), "")]);
    });
}

fn items(s: &Bandwidth) -> Vec<Item> {
    let mut out: std::collections::HashMap<String, Item> = std::collections::HashMap::new();
    for u in s.usage.values() {
        out.insert(
            u.key.clone(),
            Item {
                key: u.key.clone(),
                name: u.name.clone(),
                exe: u.exe.clone(),
                in_rate: u.in_rate,
                out_rate: u.out_rate,
                rule: s.rules.get(&u.key).cloned(),
            },
        );
    }
    for r in s.rules.values() {
        out.entry(r.key.clone()).or_insert_with(|| Item {
            key: r.key.clone(),
            name: r.name.clone(),
            exe: r.exe.clone(),
            in_rate: 0.0,
            out_rate: 0.0,
            rule: Some(r.clone()),
        });
    }
    let q = s.query.trim().to_lowercase();
    let mut list: Vec<Item> = out
        .into_values()
        .filter(|i| match s.filter {
            1 => i.rule.as_ref().is_some_and(|r| r.limited()),
            2 => i.rule.as_ref().is_some_and(|r| r.block != Access::Allowed),
            _ => true,
        })
        .filter(|i| q.is_empty() || i.name.to_lowercase().contains(&q))
        .collect();
    list.sort_by(|a, b| b.rule.is_some().cmp(&a.rule.is_some()).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    list
}

fn columns(rect: Rect) -> [Rect; 6] {
    let r = rect.shrink2(vec2(10.0, 0.0));
    let mut x = r.right();
    let mut take = |w: f32| {
        let c = Rect::from_min_max(pos2(x - w, r.top()), pos2(x, r.bottom()));
        x -= w + COL_GAP;
        c
    };
    let access = take(ACCESS_W);
    let up_limit = take(LIMIT_W);
    let down_limit = take(LIMIT_W);
    let up = take(RATE_W);
    let down = take(RATE_W);
    let app = Rect::from_min_max(r.min, pos2(x, r.bottom()));
    [app, down, up, down_limit, up_limit, access]
}

fn apps(ui: &mut Ui, t: &Theme, s: &mut Bandwidth) {
    let filter = Cell::new(s.filter);
    let query = RefCell::new(std::mem::take(&mut s.query));
    let subtitle = if s.measured {
        "Apps that used the network in the last minute, and apps with a rule"
    } else {
        "Apps with open connections, and apps with a rule. Run KomtrZ as administrator to see per-app speeds"
    };
    w::card_with(
        ui,
        t,
        "Apps",
        Some(subtitle),
        false,
        |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            w::search_field(ui, t, &mut query.borrow_mut(), "Search apps", 200.0);
            let mut f = filter.get();
            w::pill_picker(ui, t, &mut f, &[(0u8, "All"), (1, "Limited"), (2, "Blocked")], true);
            filter.set(f);
        },
        |ui| {
            s.filter = filter.get();
            s.query = query.borrow().clone();
            let list = items(s);
            ui.spacing_mut().item_spacing.y = 0.0;
            let width = ui.available_width();
            let (head, _) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());
            let cols = columns(head.translate(vec2(0.0, -3.0)));
            let titles = ["App", "Download", "Upload", "Download limit", "Upload limit", "Access"];
            for (i, (c, title)) in cols.iter().zip(titles).enumerate() {
                let right = i == 1 || i == 2;
                let g = ui.painter().layout_no_wrap(title.to_uppercase(), theme::medium(11.0), t.ink_faint);
                let x = if right { c.right() - g.size().x } else { c.left() };
                ui.painter().galley(pos2(x, c.center().y - g.size().y / 2.0), g, t.ink_faint);
            }
            ui.add_space(2.0);
            if list.is_empty() {
                let (title, detail) =
                    if s.loading { ("Measuring", "") } else { ("No apps here", "Apps show up here when they send or receive data.") };
                big_empty(ui, t, title, detail);
                return;
            }
            let down_opts = limit_options("No limit");
            let access = access_options();
            for item in &list {
                row(ui, t, s, item, &down_opts, &access);
                ui.add_space(2.0);
            }
        },
    );
    s.query = query.into_inner();
}

fn row(ui: &mut Ui, t: &Theme, s: &mut Bandwidth, item: &Item, limits: &[(u64, String)], access: &[(Access, String)]) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 44.0), Sense::hover());
    if ui.rect_contains_pointer(rect) {
        ui.painter().rect_filled(rect, 9.0, alpha(t.raised, 0.55));
    }
    let [app, down, up, down_limit, up_limit, acc] = columns(rect);
    let rule = item.rule.clone().unwrap_or_else(|| Rule::new(&item.key, &item.name, &item.exe));
    let blocked = rule.block != Access::Allowed;
    let mut cell = ui.new_child(UiBuilder::new().max_rect(app).layout(Layout::left_to_right(Align::Center)));
    cell.spacing_mut().item_spacing.x = 10.0;
    w::avatar(&mut cell, t, &item.name, &item.exe, 20.0);
    w::text(&mut cell, &item.name, theme::body(13.0), if blocked { t.ink_soft } else { t.ink });

    let p = ui.painter();
    let rate = |v: f64| if v > 0.0 { fmt::rate(v) } else { "-".into() };
    p.text(pos2(down.right(), down.center().y), Align2::RIGHT_CENTER, rate(item.in_rate), theme::mono(12.0), t.ink);
    p.text(pos2(up.right(), up.center().y), Align2::RIGHT_CENTER, rate(item.out_rate), theme::mono(12.0), t.ink_soft);

    let picker_rect = |c: Rect, w: f32| Rect::from_min_size(pos2(c.left(), c.center().y - 17.0), vec2(w, 34.0));
    let id = Id::unique(("bw-row", &item.key));
    let mut cell = ui.new_child(UiBuilder::new().max_rect(picker_rect(down_limit, LIMIT_W)));
    if s.caps.download_limits {
        if let Some(v) = dropdown(&mut cell, t, id.with("down"), &rule.down, limits, LIMIT_W) {
            s.update(&item.key, &item.name, &item.exe, |r| r.down = v);
        }
    } else {
        unavailable(&mut cell, t, LIMIT_W, NO_DOWNLOAD);
    }
    let mut cell = ui.new_child(UiBuilder::new().max_rect(picker_rect(up_limit, LIMIT_W)));
    if let Some(v) = dropdown(&mut cell, t, id.with("up"), &rule.up, limits, LIMIT_W) {
        s.update(&item.key, &item.name, &item.exe, |r| r.up = v);
    }
    let mut cell = ui.new_child(UiBuilder::new().max_rect(picker_rect(acc, ACCESS_W)));
    if let Some(v) = dropdown(&mut cell, t, id.with("access"), &rule.block, access, ACCESS_W) {
        s.update(&item.key, &item.name, &item.exe, |r| r.block = v);
    }
}

fn big_empty(ui: &mut Ui, t: &Theme, title: &str, detail: &str) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 160.0), Sense::hover());
    let p = ui.painter();
    let h = if detail.is_empty() { 26.0 + 10.0 + 16.0 } else { 26.0 + 10.0 + 16.0 + 10.0 + 16.0 };
    let mut y = rect.center().y - h / 2.0;
    icon_glyph(p, pos2(rect.center().x, y + 13.0), Icon::Bandwidth, 26.0, t.ink_faint);
    y += 36.0;
    p.text(pos2(rect.center().x, y + 8.0), Align2::CENTER_CENTER, title, theme::medium(13.0), t.ink);
    y += 26.0;
    if !detail.is_empty() {
        p.text(pos2(rect.center().x, y + 8.0), Align2::CENTER_CENTER, detail, theme::body(12.0), t.ink_soft);
    }
}

fn pill_width(ui: &Ui, label: &str, icon: bool) -> f32 {
    let g = ui.painter().layout_no_wrap(label.to_string(), theme::medium(12.0), Color32::WHITE);
    g.size().x + if icon { 20.0 } else { 0.0 } + 28.0
}

fn pill(ui: &mut Ui, t: &Theme, label: &str, glyph: Option<&str>, prominent: bool, destructive: bool, enabled: bool) -> egui::Response {
    let size = vec2(pill_width(ui, label, glyph.is_some()), 30.0);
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
    if let Some(g) = glyph {
        p.text(pos2(x + 7.0, rect.center().y), Align2::CENTER_CENTER, g, theme::icon(14.0), alpha(fg, dim));
        x += 20.0;
    }
    p.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, label, theme::medium(12.0), alpha(fg, dim));
    if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
}

fn fit(ui: &Ui, text: &str, font: egui::FontId, max: f32) -> String {
    let wide = |s: &str| ui.painter().layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x;
    if wide(text) <= max {
        return text.to_string();
    }
    let mut s: String = text.to_string();
    while s.chars().count() > 1 && wide(&format!("{s}...")) > max {
        s.pop();
    }
    format!("{s}...")
}

fn dropdown<V: PartialEq + Copy>(ui: &mut Ui, t: &Theme, id: Id, value: &V, options: &[(V, String)], width: f32) -> Option<V> {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let popup_id = Popup::default_response_id(&resp);
    let open = Popup::is_id_open(ui.ctx(), popup_id);
    let p = ui.painter();
    p.rect_filled(rect, 17.0, if resp.hovered() || open { alpha(t.ink_ghost, 0.6) } else { t.well });
    let current = options.iter().find(|(v, _)| v == value).map(|(_, l)| l.as_str()).unwrap_or("");
    let label = fit(ui, current, theme::medium(12.5), width - 14.0 - 14.0 - 18.0);
    p.text(pos2(rect.left() + 14.0, rect.center().y), Align2::LEFT_CENTER, label, theme::medium(12.5), t.ink);
    let caret = if open { ph::CARET_UP } else { ph::CARET_DOWN };
    p.text(pos2(rect.right() - 19.0, rect.center().y), Align2::CENTER_CENTER, caret, theme::icon(11.5), t.ink_soft);

    let mut picked = None;
    let frame = Frame::new()
        .fill(t.panel)
        .corner_radius(12.0)
        .stroke(Stroke::new(1.0, t.line))
        .inner_margin(Margin::same(6))
        .shadow(egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: alpha(Color32::BLACK, if t.dark { 0.45 } else { 0.14 }) });
    Popup::from_toggle_button_response(&resp).gap(6.0).frame(frame).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        let w = width + 8.0;
        ui.set_width(w);
        ui.spacing_mut().item_spacing.y = 2.0;
        for (i, (v, label)) in options.iter().enumerate() {
            let (r, _) = ui.allocate_exact_size(vec2(w, 32.0), Sense::hover());
            let resp = ui.interact(r, id.with(("opt", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let on = v == value;
            let p = ui.painter();
            if on {
                p.rect_filled(r, 9.0, t.raised);
            } else if resp.hovered() {
                p.rect_filled(r, 9.0, alpha(t.raised, 0.55));
            }
            let font = if on { theme::medium(13.0) } else { theme::body(13.0) };
            p.text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, label, font, t.ink);
            if on {
                p.text(pos2(r.right() - 18.0, r.center().y), Align2::CENTER_CENTER, ph::CHECK, theme::icon(12.0), t.accent);
            }
            if resp.clicked() {
                picked = Some(*v);
            }
        }
    });
    if picked.is_some() {
        Popup::close_id(ui.ctx(), popup_id);
    }
    picked.filter(|v| v != value)
}

fn unavailable(ui: &mut Ui, t: &Theme, width: f32, tip: &str) {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 17.0, alpha(t.well, 0.6));
    p.text(pos2(rect.left() + 14.0, rect.center().y), Align2::LEFT_CENTER, "Not available", theme::medium(12.5), t.ink_faint);
    resp.on_hover_text(tip);
}
