use super::Ctx;
use crate::data::{self, Proc};
use crate::fmt;
use crate::icons::Icon;
use crate::theme::{self, Measure, Theme, alpha};
use crate::widgets::{self as w, icon_glyph};
use egui::{Align, Align2, CursorIcon, Frame, Layout, Margin, Rect, Sense, Stroke, Ui, pos2, vec2};
use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    List,
    Tree,
    Apps,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Mine,
    Apps,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Hash)]
pub enum Col {
    Name,
    #[default]
    Cpu,
    Memory,
    Threads,
    Disk,
    Energy,
    Pid,
    User,
}

const COLS: [Col; 8] = [Col::Name, Col::Cpu, Col::Memory, Col::Threads, Col::Disk, Col::Energy, Col::Pid, Col::User];

impl Col {
    fn title(self) -> &'static str {
        match self {
            Self::Name => "Process",
            Self::Cpu => "% CPU",
            Self::Memory => "Memory",
            Self::Threads => "Threads",
            Self::Disk => "Disk",
            Self::Energy => "Power",
            Self::Pid => "PID",
            Self::User => "User",
        }
    }

    fn width(self) -> f32 {
        match self {
            Self::Name => 0.0,
            Self::Cpu => 70.0,
            Self::Memory => 86.0,
            Self::Threads => 64.0,
            Self::Disk => 96.0,
            Self::Energy => 70.0,
            Self::Pid => 64.0,
            Self::User => 96.0,
        }
    }
}

#[derive(Default)]
pub struct ProcState {
    pub mode: Mode,
    pub filter: Filter,
    pub sort: Col,
    pub ascending: bool,
    pub query: String,
    pub selected: Option<u32>,
    selection: BTreeSet<u32>,
    collapsed: HashSet<u32>,
    expanded: HashSet<String>,
    hide_inspector: bool,
    confirm: Option<(Vec<(u32, String)>, bool)>,
    focus: Option<u32>,
}

struct Group<'a> {
    key: String,
    name: String,
    icon: String,
    procs: Vec<&'a Proc>,
    cpu: f64,
    memory: f64,
    threads: u32,
    disk: f64,
    watts: f64,
}

enum Row<'a> {
    P { p: &'a Proc, depth: usize, kids: bool },
    G(Group<'a>),
}

impl Row<'_> {
    fn height(&self) -> f32 {
        if matches!(self, Row::G(_)) { 32.0 } else { 30.0 }
    }
}

fn group_key(p: &Proc) -> (String, String, String) {
    match &p.bundle {
        Some(b) => (b.path.clone(), b.name.clone(), b.path.clone()),
        None => (format!("proc:{}", p.app_name()), p.app_name(), p.exe.clone()),
    }
}

fn proc_key(p: &Proc, col: Col) -> f64 {
    match col {
        Col::Cpu => p.cpu,
        Col::Memory => p.memory,
        Col::Threads => p.threads.unwrap_or(0) as f64,
        Col::Disk => p.read_rate + p.write_rate,
        Col::Energy => p.watts.unwrap_or(0.0),
        Col::Pid => p.pid as f64,
        Col::Name | Col::User => 0.0,
    }
}

fn sort_procs(list: &mut [&Proc], col: Col, asc: bool) {
    list.sort_by(|a, b| {
        let o = match col {
            Col::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            Col::User => a.user.cmp(&b.user),
            _ => {
                let (ka, kb) = (proc_key(a, col), proc_key(b, col));
                if ka == kb { a.pid.cmp(&b.pid) } else { ka.total_cmp(&kb) }
            }
        };
        if asc { o } else { o.reverse() }
    });
}

fn walk<'a>(p: &'a Proc, depth: usize, st: &ProcState, children: &HashMap<u32, Vec<&'a Proc>>, out: &mut Vec<Row<'a>>) {
    let kids = children.get(&p.pid).cloned().unwrap_or_default();
    out.push(Row::P { p, depth, kids: !kids.is_empty() });
    if !st.collapsed.contains(&p.pid) && depth < 64 {
        let mut kids = kids;
        sort_procs(&mut kids, st.sort, st.ascending);
        for k in kids {
            walk(k, depth + 1, st, children, out);
        }
    }
}

fn build_rows<'a>(st: &ProcState, list: &[&'a Proc]) -> Vec<Row<'a>> {
    match st.mode {
        Mode::List => {
            let mut v = list.to_vec();
            sort_procs(&mut v, st.sort, st.ascending);
            v.into_iter().map(|p| Row::P { p, depth: 0, kids: false }).collect()
        }
        Mode::Tree => {
            let pids: HashSet<u32> = list.iter().map(|p| p.pid).collect();
            let mut children: HashMap<u32, Vec<&Proc>> = HashMap::new();
            let mut roots = vec![];
            for p in list {
                match p.parent {
                    Some(pp) if pids.contains(&pp) && pp != p.pid => children.entry(pp).or_default().push(p),
                    _ => roots.push(*p),
                }
            }
            let mut out = vec![];
            sort_procs(&mut roots, st.sort, st.ascending);
            for r in roots {
                walk(r, 0, st, &children, &mut out);
            }
            out
        }
        Mode::Apps => {
            let mut map: HashMap<String, Group> = HashMap::new();
            for p in list {
                let (key, name, icon) = group_key(p);
                let g = map.entry(key.clone()).or_insert_with(|| Group {
                    key,
                    name,
                    icon,
                    procs: vec![],
                    cpu: 0.0,
                    memory: 0.0,
                    threads: 0,
                    disk: 0.0,
                    watts: 0.0,
                });
                g.procs.push(p);
                g.cpu += p.cpu;
                g.memory += p.memory;
                g.threads += p.threads.unwrap_or(0);
                g.disk += p.read_rate + p.write_rate;
                g.watts += p.watts.unwrap_or(0.0);
                if g.icon.is_empty() {
                    g.icon = p.exe.clone();
                }
            }
            let mut groups: Vec<Group> = map.into_values().collect();
            groups.sort_by(|a, b| {
                let o = match st.sort {
                    Col::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                    Col::Memory => a.memory.total_cmp(&b.memory),
                    Col::Energy => a.watts.total_cmp(&b.watts),
                    Col::Disk => a.disk.total_cmp(&b.disk),
                    Col::Threads => a.threads.cmp(&b.threads),
                    _ => a.cpu.total_cmp(&b.cpu),
                };
                if st.ascending { o } else { o.reverse() }
            });
            let mut out = vec![];
            for g in groups {
                let open = st.expanded.contains(&g.key);
                let mut kids = g.procs.clone();
                out.push(Row::G(g));
                if open {
                    sort_procs(&mut kids, st.sort, st.ascending);
                    out.extend(kids.into_iter().map(|p| Row::P { p, depth: 1, kids: false }));
                }
            }
            out
        }
    }
}

fn hidden_columns(width: f32) -> HashSet<Col> {
    let mut hidden: HashSet<Col> = HashSet::new();
    if !cfg!(target_os = "macos") {
        hidden.insert(Col::Energy);
    }
    let needed = |h: &HashSet<Col>| {
        20.0 + 190.0 + 12.0 + COLS.iter().filter(|c| **c != Col::Name && !h.contains(c)).map(|c| c.width() + 12.0).sum::<f32>()
    };
    for col in [Col::User, Col::Pid, Col::Threads, Col::Energy, Col::Disk] {
        if needed(&hidden) > width {
            hidden.insert(col);
        }
    }
    hidden
}

enum Act {
    Quit(Vec<u32>, bool),
    Select(u32),
    Reveal(String),
    Copy(String),
    Only(String),
}

pub fn show(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let f = c.f.clone();
    let st = &mut *c.procs;
    if let Some(pid) = st.selected.take() {
        st.selection = BTreeSet::from([pid]);
        st.focus = Some(pid);
        st.hide_inspector = false;
    }
    let all = &f.s.procs;

    ui.add_space(-4.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        w::pill_picker(ui, &t, &mut st.mode, &[(Mode::List, "List"), (Mode::Tree, "Tree"), (Mode::Apps, "By App")], false);
        w::pill_picker(ui, &t, &mut st.filter, &[(Filter::All, "All"), (Filter::Mine, "My Processes"), (Filter::Apps, "Apps")], true);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if w::square_button(ui, &t, Icon::SidebarRight, 30.0, !st.hide_inspector, false, "Inspector").clicked() {
                st.hide_inspector = !st.hide_inspector;
            }
            let width = (ui.available_width() - 10.0).clamp(120.0, 280.0);
            w::search_field(ui, &t, &mut st.query, "Search by name, path, PID or user", width);
        });
    });
    ui.add_space(10.0);

    let q = st.query.trim().to_lowercase();
    let list: Vec<&Proc> = all
        .iter()
        .filter(|p| match st.filter {
            Filter::All => true,
            Filter::Mine => p.mine,
            Filter::Apps => p.bundle.is_some() || (cfg!(windows) && p.exe.to_lowercase().contains("\\program files")),
        })
        .filter(|p| {
            q.is_empty()
                || p.name.to_lowercase().contains(&q)
                || p.exe.to_lowercase().contains(&q)
                || p.pid.to_string() == q
                || p.user.to_lowercase().contains(&q)
        })
        .collect();
    let rows = build_rows(st, &list);

    let inspected =
        (st.selection.len() == 1).then(|| st.selection.first().copied()).flatten().and_then(|pid| all.iter().find(|p| p.pid == pid));
    let show_inspector = !st.hide_inspector && inspected.is_some() && ui.available_width() > 760.0;
    let total_w = ui.available_width();
    let table_w = if show_inspector { total_w - 330.0 - w::GAP } else { total_w };
    let height = ui.available_height() - 32.0;

    let mut actions = vec![];
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = w::GAP;
        ui.allocate_ui_with_layout(vec2(table_w, height), Layout::top_down(Align::Min), |ui| {
            ui.set_width(table_w);
            table(ui, &t, st, &rows, all, height, &mut actions);
        });
        if show_inspector && let Some(p) = inspected {
            ui.allocate_ui_with_layout(vec2(330.0, height), Layout::top_down(Align::Min), |ui| {
                ui.set_width(330.0);
                inspector(ui, &t, p, all, height, &mut actions);
            });
        }
    });

    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let threads: u64 = all.iter().map(|p| p.threads.unwrap_or(0) as u64).sum();
        let threads = f.thread_total().unwrap_or(threads);
        w::text(
            ui,
            format!("{} of {} processes / {} threads", list.len(), all.len(), fmt::number(threads)),
            theme::mono(12.0),
            t.ink_faint,
        );
        if !st.selection.is_empty() {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if w::pill_button(ui, &t, "Force Quit", Some(Icon::Power), true, true, true).clicked() {
                    actions.push(Act::Quit(st.selection.iter().copied().collect(), true));
                }
                if w::pill_button(ui, &t, "Quit", Some(Icon::Close), false, false, true).clicked() {
                    actions.push(Act::Quit(st.selection.iter().copied().collect(), false));
                }
                w::text(ui, format!("{} selected", st.selection.len()), theme::body(12.0), t.ink_soft);
            });
        }
    });

    for a in actions {
        match a {
            Act::Quit(pids, force) => {
                let list: Vec<(u32, String)> =
                    pids.iter().filter_map(|pid| all.iter().find(|p| p.pid == *pid).map(|p| (p.pid, p.name.clone()))).collect();
                if !list.is_empty() {
                    st.confirm = Some((list, force));
                }
            }
            Act::Select(pid) => {
                st.selection = BTreeSet::from([pid]);
                st.focus = Some(pid);
            }
            Act::Reveal(path) => data::reveal_in_files(&path),
            Act::Copy(s) => ui.ctx().copy_text(s),
            Act::Only(name) => st.query = name,
        }
    }

    confirm_dialog(ui, c);
}

fn confirm_dialog(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let Some((list, force)) = c.procs.confirm.clone() else { return };
    let mut close = false;
    let modal = egui::Modal::new(egui::Id::unique("proc-quit"))
        .frame(Frame::new().fill(t.raised).corner_radius(14.0).inner_margin(Margin::same(22)));
    modal.show(ui.ctx(), |ui| {
        ui.set_width(380.0);
        ui.spacing_mut().item_spacing.y = 10.0;
        let label = if list.len() == 1 { format!("\u{201C}{}\u{201D}", list[0].1) } else { format!("{} processes", list.len()) };
        w::text(ui, format!("{}{label}?", if force { "Force quit " } else { "Quit " }), theme::semibold(16.0), t.ink);
        ui.label(
            egui::RichText::new(if force {
                "The process ends at once, without saving. This can't be undone."
            } else {
                "The process quits as it would on its own. Unsaved changes may be lost."
            })
            .font(theme::body(13.0))
            .color(t.ink_soft),
        );
        ui.add_space(6.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if w::pill_button(ui, &t, if force { "Force Quit" } else { "Quit" }, None, true, true, true).clicked() {
                let failed = list.iter().filter(|(pid, _)| !data::quit_process(*pid, force)).count();
                c.toast = Some(if failed == 0 {
                    (if force { format!("Force quit {} processes", list.len()) } else { "Quit sent".into() }, false)
                } else {
                    (format!("Couldn't quit {failed} of {}", list.len()), true)
                });
                for (pid, _) in &list {
                    c.procs.selection.remove(pid);
                }
                close = true;
            }
            if w::pill_button(ui, &t, "Cancel", None, false, false, true).clicked() {
                close = true;
            }
        });
    });
    if close || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        c.procs.confirm = None;
    }
}

fn header_label(ui: &Ui, t: &Theme, r: Rect, col: Col, on: bool, asc: bool) {
    let color = if on { t.ink } else { t.ink_faint };
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &col.title().to_uppercase(),
        0.0,
        egui::TextFormat { font_id: theme::medium(11.0), color, extra_letter_spacing: 0.4, ..Default::default() },
    );
    let g = ui.painter().layout_job(job);
    let chev = if on { 14.0 } else { 0.0 };
    let x = if col == Col::Name { r.left() } else { r.right() - g.size().x - chev };
    let y = r.center().y - g.size().y / 2.0;
    let gw = g.size().x;
    ui.painter().galley(pos2(x, y), g, color);
    if on {
        icon_glyph(ui.painter(), pos2(x + gw + 9.0, r.center().y), if asc { Icon::ChevronUp } else { Icon::ChevronDown }, 10.0, t.ink);
    }
}

fn table(ui: &mut Ui, t: &Theme, st: &mut ProcState, rows: &[Row], all: &[Proc], height: f32, actions: &mut Vec<Act>) {
    Frame::new().fill(t.panel).corner_radius(theme::RADIUS).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_height(height);
        let width = ui.available_width();
        let hidden = hidden_columns(width);
        let cols: Vec<Col> = COLS.iter().copied().filter(|c| *c != Col::Name && !hidden.contains(c)).collect();
        let fixed: f32 = cols.iter().map(|c| c.width() + 12.0).sum();
        let name_w = (width - 20.0 - fixed - 12.0).max(60.0);
        let col_x = |left: f32| {
            let mut out = vec![(Col::Name, left + 16.0, name_w)];
            let mut x = left + 10.0 + name_w + 12.0;
            for c in &cols {
                out.push((*c, x + 6.0, c.width()));
                x += c.width() + 12.0;
            }
            out
        };

        let (hr, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
        for (col, x, w_) in col_x(hr.left()) {
            let r = Rect::from_min_size(pos2(x, hr.top()), vec2(w_, 34.0));
            let resp = ui.interact(r, ui.scope_id().with(("proc-hdr", col)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let on = st.sort == col;
            header_label(ui, t, r, col, on, st.ascending);
            if resp.clicked() {
                if on {
                    st.ascending = !st.ascending;
                } else {
                    st.sort = col;
                    st.ascending = matches!(col, Col::Name | Col::User);
                }
            }
        }
        ui.painter().line_segment([pos2(hr.left(), hr.bottom() - 0.5), pos2(hr.right(), hr.bottom() - 0.5)], Stroke::new(1.0, t.line));

        let max_cpu = all.iter().map(|p| p.cpu).fold(0.0, f64::max).max(0.01);
        let mut tops = Vec::with_capacity(rows.len());
        let mut y = 4.0;
        for r in rows {
            tops.push(y);
            y += r.height() + 1.0;
        }
        let content_h = y + 4.0;
        let mut area = egui::ScrollArea::vertical().id_salt("proc-table").auto_shrink([false, false]);
        if let Some(pid) = st.focus.take()
            && let Some(i) = rows.iter().position(|r| matches!(r, Row::P { p, .. } if p.pid == pid))
        {
            area = area.vertical_scroll_offset((tops[i] - (height - 34.0) / 2.0).max(0.0));
        }
        let cpu_tint = t.accent_tint(Measure::Cpu);
        area.show_viewport(ui, |ui, view| {
            ui.set_height(content_h);
            let origin = ui.min_rect().top();
            let left = ui.min_rect().left();
            let first = tops.partition_point(|top| *top + 33.0 < view.top());
            for (i, row) in rows.iter().enumerate().skip(first) {
                if tops[i] > view.bottom() {
                    break;
                }
                let rect = Rect::from_min_size(pos2(left, origin + tops[i]), vec2(width, row.height()));
                let resp = ui.interact(rect, ui.scope_id().with(("proc-row", i)), Sense::click());
                let selected = matches!(row, Row::P { p, .. } if st.selection.contains(&p.pid));
                let bg = if selected {
                    Some(t.raised)
                } else if resp.hovered() {
                    Some(alpha(t.raised, 0.55))
                } else {
                    None
                };
                if let Some(bg) = bg {
                    ui.painter().rect_filled(rect, 9.0, bg);
                }
                if selected {
                    ui.painter().rect_filled(
                        Rect::from_center_size(pos2(rect.left() + 3.5, rect.center().y), vec2(3.0, 16.0)),
                        1.5,
                        cpu_tint,
                    );
                }
                let cy = rect.center().y;
                let xs = col_x(rect.left());
                let (_, nx, nw) = xs[0];
                let clip = ui
                    .painter()
                    .with_clip_rect(Rect::from_min_size(pos2(nx, rect.top()), vec2(nw, rect.height())).intersect(ui.clip_rect()));
                match row {
                    Row::G(g) => {
                        let open = st.expanded.contains(&g.key);
                        if g.procs.len() > 1 {
                            icon_glyph(
                                &clip,
                                pos2(nx + 7.0, cy),
                                if open { Icon::ChevronDown } else { Icon::ChevronRight },
                                11.0,
                                t.ink_faint,
                            );
                        }
                        icon_at(ui, t, &g.name, &g.icon, pos2(nx + 22.0, cy - 9.0), 18.0);
                        let ng = clip.layout_no_wrap(g.name.clone(), theme::medium(13.0), t.ink);
                        let nwid = ng.size().x;
                        clip.galley(pos2(nx + 48.0, cy - ng.size().y / 2.0), ng, t.ink);
                        clip.text(
                            pos2(nx + 48.0 + nwid + 8.0, cy),
                            Align2::LEFT_CENTER,
                            g.procs.len().to_string(),
                            theme::mono(11.0),
                            t.ink_faint,
                        );
                        for &(col, x, cw) in &xs[1..] {
                            let text = match col {
                                Col::Cpu => format!("{:.1}", g.cpu * 100.0),
                                Col::Memory => fmt::bytes(g.memory),
                                Col::Threads => g.threads.to_string(),
                                Col::Disk if g.disk > 0.0 => fmt::rate(g.disk),
                                Col::Disk => "-".into(),
                                Col::Energy => format!("{:.2}", g.watts),
                                _ => String::new(),
                            };
                            num_cell(ui, t, x, cw, cy, &text, (col == Col::Cpu).then_some(g.cpu / max_cpu), cpu_tint);
                        }
                        if resp.clicked() {
                            if open {
                                st.expanded.remove(&g.key);
                            } else {
                                st.expanded.insert(g.key.clone());
                            }
                        }
                        resp.context_menu(|ui| {
                            let pids: Vec<u32> = g.procs.iter().map(|p| p.pid).collect();
                            if ui.button(format!("Quit {}", g.name)).clicked() {
                                actions.push(Act::Quit(pids.clone(), false));
                                ui.close();
                            }
                            if ui.button(format!("Force Quit {}", g.name)).clicked() {
                                actions.push(Act::Quit(pids, true));
                                ui.close();
                            }
                            if !g.icon.is_empty() && ui.button(reveal_label()).clicked() {
                                actions.push(Act::Reveal(g.icon.clone()));
                                ui.close();
                            }
                        });
                    }
                    Row::P { p, depth, kids } => {
                        let x = nx + *depth as f32 * 16.0;
                        if *kids {
                            let cr = Rect::from_center_size(pos2(x + 7.0, cy), vec2(18.0, 18.0));
                            let collapsed = st.collapsed.contains(&p.pid);
                            icon_glyph(
                                &clip,
                                cr.center(),
                                if collapsed { Icon::ChevronRight } else { Icon::ChevronDown },
                                11.0,
                                t.ink_faint,
                            );
                            if ui.interact(cr, ui.scope_id().with(("chev", p.pid)), Sense::click()).clicked() {
                                if collapsed {
                                    st.collapsed.remove(&p.pid);
                                } else {
                                    st.collapsed.insert(p.pid);
                                }
                            }
                        }
                        let x = x + 22.0;
                        let icon = p.bundle.as_ref().map(|b| b.path.as_str()).unwrap_or(&p.exe);
                        icon_at(ui, t, &p.app_name(), icon, pos2(x, cy - 9.0), 18.0);
                        clip.text(pos2(x + 26.0, cy), Align2::LEFT_CENTER, &p.name, theme::body(13.0), t.ink);
                        for &(col, x, cw) in &xs[1..] {
                            let text = match col {
                                Col::Cpu => format!("{:.1}", p.cpu * 100.0),
                                Col::Memory => fmt::bytes(p.memory),
                                Col::Threads => p.threads.map(|n| n.to_string()).unwrap_or("-".into()),
                                Col::Disk if p.read_rate + p.write_rate > 0.0 => fmt::rate(p.read_rate + p.write_rate),
                                Col::Disk => "-".into(),
                                Col::Energy => p.watts.map(|v| format!("{v:.2}")).unwrap_or("-".into()),
                                Col::Pid => p.pid.to_string(),
                                Col::User => p.user.clone(),
                                Col::Name => String::new(),
                            };
                            num_cell(ui, t, x, cw, cy, &text, (col == Col::Cpu).then_some(p.cpu / max_cpu), cpu_tint);
                        }
                        if resp.clicked() {
                            if ui.input(|i| i.modifiers.command) {
                                if !st.selection.remove(&p.pid) {
                                    st.selection.insert(p.pid);
                                }
                            } else {
                                st.selection = BTreeSet::from([p.pid]);
                            }
                        }
                        resp.context_menu(|ui| process_menu(ui, st, p, actions));
                    }
                }
            }
        });
    });
}

fn reveal_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "Show in Finder"
    } else if cfg!(windows) {
        "Show in Explorer"
    } else {
        "Show in Files"
    }
}

fn process_menu(ui: &mut Ui, st: &ProcState, p: &Proc, actions: &mut Vec<Act>) {
    let targets: Vec<u32> =
        if st.selection.contains(&p.pid) && st.selection.len() > 1 { st.selection.iter().copied().collect() } else { vec![p.pid] };
    let n = targets.len();
    let mut item = |ui: &mut Ui, label: String, act: Act| {
        if ui.button(label).clicked() {
            actions.push(act);
            ui.close();
        }
    };
    item(ui, if n > 1 { format!("Quit {n} Processes") } else { "Quit".into() }, Act::Quit(targets.clone(), false));
    item(ui, if n > 1 { format!("Force Quit {n} Processes") } else { "Force Quit".into() }, Act::Quit(targets, true));
    ui.separator();
    if !p.exe.is_empty() {
        let path = p.bundle.as_ref().map(|b| b.path.clone()).unwrap_or_else(|| p.exe.clone());
        item(ui, reveal_label().into(), Act::Reveal(path));
    }
    item(ui, "Copy PID".into(), Act::Copy(p.pid.to_string()));
    if !p.exe.is_empty() {
        item(ui, "Copy Path".into(), Act::Copy(p.exe.clone()));
    }
    ui.separator();
    item(ui, format!("Show Only \u{201C}{}\u{201D}", p.name), Act::Only(p.name.clone()));
}

fn icon_at(ui: &mut Ui, t: &Theme, name: &str, exe: &str, at: egui::Pos2, size: f32) {
    let mut child = ui
        .new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(at, vec2(size, size))).layout(Layout::left_to_right(Align::Center)));
    w::avatar(&mut child, t, name, exe, size);
}

#[allow(clippy::too_many_arguments)]
fn num_cell(ui: &Ui, t: &Theme, x: f32, w_: f32, cy: f32, text: &str, bar: Option<f64>, tint: egui::Color32) {
    let p = ui.painter();
    if let Some(b) = bar
        && b > 0.005
    {
        let bw = (w_ * b as f32).clamp(4.0, w_);
        p.rect_filled(Rect::from_min_size(pos2(x + w_ - bw, cy - 9.0), vec2(bw, 18.0)), 9.0, alpha(tint, 0.18));
    }
    let color = if text == "-" { t.ink_faint } else { t.ink };
    p.with_clip_rect(Rect::from_min_size(pos2(x, cy - 15.0), vec2(w_, 30.0)).intersect(ui.clip_rect())).text(
        pos2(x + w_ - 2.0, cy),
        Align2::RIGHT_CENTER,
        text,
        theme::mono(12.0),
        color,
    );
}

fn inspector(ui: &mut Ui, t: &Theme, p: &Proc, all: &[Proc], height: f32, actions: &mut Vec<Act>) {
    Frame::new().fill(t.panel).corner_radius(theme::RADIUS).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_height(height);
        egui::ScrollArea::vertical().id_salt("proc-inspector").auto_shrink([false, false]).show(ui, |ui| {
            Frame::new().inner_margin(Margin::same(18)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 16.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let icon = p.bundle.as_ref().map(|b| b.path.as_str()).unwrap_or(&p.exe);
                    w::avatar(ui, t, &p.app_name(), icon, 40.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        w::text(ui, &p.name, theme::semibold(17.0), t.ink);
                        w::text(ui, format!("PID {}", p.pid), theme::mono(12.0), t.ink_faint);
                    });
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if w::pill_button(ui, t, "Quit", Some(Icon::Close), false, false, true).clicked() {
                        actions.push(Act::Quit(vec![p.pid], false));
                    }
                    if w::pill_button(ui, t, "Force Quit", None, true, true, true).clicked() {
                        actions.push(Act::Quit(vec![p.pid], true));
                    }
                });
                ui.columns(2, |cols| {
                    cols[0].spacing_mut().item_spacing.y = 14.0;
                    cols[1].spacing_mut().item_spacing.y = 14.0;
                    w::stat_cell(&mut cols[0], t, "CPU", &format!("{:.1}", p.cpu * 100.0), "%", 20.0);
                    let (n, u) = fmt::bytes_parts(p.memory);
                    w::stat_cell(&mut cols[1], t, "Memory", &n, &u, 20.0);
                    w::stat_cell(&mut cols[0], t, "Threads", &p.threads.map(|n| n.to_string()).unwrap_or("-".into()), "", 20.0);
                    match p.watts {
                        Some(v) => w::stat_cell(&mut cols[1], t, "Power", &format!("{v:.2}"), "W", 20.0),
                        None => {
                            let (n, u) = fmt::rate_parts(p.read_rate + p.write_rate);
                            w::stat_cell(&mut cols[1], t, "Disk", &n, &u, 20.0)
                        }
                    }
                });
                section(ui, t, "Details", |ui| {
                    w::key_value(ui, t, "User", if p.user.is_empty() { "-" } else { &p.user });
                    if let Some(parent) = p.parent.and_then(|pp| all.iter().find(|x| x.pid == pp)) {
                        ui.horizontal(|ui| {
                            w::text(ui, "Parent", theme::body(12.0), t.ink_soft);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let r = ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(format!("{} ({})", parent.name, parent.pid))
                                            .font(theme::mono(12.0))
                                            .color(t.ink)
                                            .underline(),
                                    )
                                    .sense(Sense::click()),
                                );
                                if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                    actions.push(Act::Select(parent.pid));
                                }
                            });
                        });
                    }
                    if p.started > 0 {
                        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                        w::key_value(ui, t, "Running for", &fmt::duration(now.saturating_sub(p.started) as f64));
                    }
                    w::key_value(ui, t, "Disk read", &fmt::rate(p.read_rate));
                    w::key_value(ui, t, "Disk written", &fmt::rate(p.write_rate));
                });
                if !p.exe.is_empty() {
                    section(ui, t, "Run from", |ui| {
                        ui.add(egui::Label::new(egui::RichText::new(&p.exe).font(theme::mono(11.0)).color(t.ink_soft)).wrap());
                        ui.horizontal(|ui| {
                            if w::pill_button(ui, t, reveal_label(), None, false, false, true).clicked() {
                                actions.push(Act::Reveal(p.bundle.as_ref().map(|b| b.path.clone()).unwrap_or_else(|| p.exe.clone())));
                            }
                            if w::pill_button(ui, t, "Copy", None, false, false, true).clicked() {
                                actions.push(Act::Copy(p.exe.clone()));
                            }
                        });
                    });
                }
                let kids: Vec<&Proc> = all.iter().filter(|x| x.parent == Some(p.pid)).collect();
                if !kids.is_empty() {
                    section(ui, t, "Children", |ui| {
                        for k in kids.iter().take(20) {
                            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
                            icon_at(ui, t, &k.app_name(), &k.exe, pos2(r.left(), r.center().y - 7.0), 14.0);
                            ui.painter().text(pos2(r.left() + 22.0, r.center().y), Align2::LEFT_CENTER, &k.name, theme::body(12.0), t.ink);
                            ui.painter().text(
                                pos2(r.right(), r.center().y),
                                Align2::RIGHT_CENTER,
                                k.pid.to_string(),
                                theme::mono(11.0),
                                t.ink_faint,
                            );
                            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                actions.push(Act::Select(k.pid));
                            }
                        }
                    });
                }
            });
        });
    });
}

fn section(ui: &mut Ui, t: &Theme, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        w::mono_label(ui, title, t.ink_faint);
        add(ui);
    });
}
