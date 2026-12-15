use super::Ctx;
use crate::features::android::{self as droid, Bridge, Entry, Kind, Res, Session, Snapshot, Status, TState, rpath};
use crate::fmt;
use crate::theme::{self, Measure, Theme, alpha};
use crate::widgets as w;
use egui::text::LayoutJob;
use egui::{
    Align, Align2, Color32, CursorIcon, Event, FontId, Frame, Galley, Key, Layout, Margin, Painter, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextFormat, Ui, UiBuilder, pos2, vec2,
};
use egui_phosphor::{bold as pr, fill as pf};
use parking_lot::Mutex;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Side {
    Pc,
    Phone,
}

impl Side {
    fn other(self) -> Self {
        match self {
            Self::Pc => Self::Phone,
            Self::Phone => Self::Pc,
        }
    }
}

type Slot = Arc<Mutex<Option<(String, Res<Vec<Entry>>)>>>;

struct Pane {
    side: Side,
    path: String,
    items: Vec<Entry>,
    loading: bool,
    error: Option<String>,
    selection: HashSet<String>,
    anchor: Option<String>,
    history: Vec<String>,
    query: String,
    slot: Slot,
}

impl Pane {
    fn new(side: Side, path: String) -> Self {
        Self {
            side,
            path,
            items: vec![],
            loading: false,
            error: None,
            selection: HashSet::new(),
            anchor: None,
            history: vec![],
            query: String::new(),
            slot: Arc::new(Mutex::new(None)),
        }
    }

    fn is_root(&self) -> bool {
        self.side == Side::Phone && self.path == "/"
    }

    fn load(&mut self, ctx: &egui::Context, serial: Option<&str>) {
        if self.side == Side::Phone && serial.is_none() {
            return;
        }
        self.loading = true;
        let (slot, path, ctx, serial, side) = (self.slot.clone(), self.path.clone(), ctx.clone(), serial.map(String::from), self.side);
        let _ = std::thread::Builder::new().name("komtr-android-list".into()).spawn(move || {
            let r = match (side, serial) {
                (Side::Phone, Some(s)) => {
                    droid::list_phone(&s, &path).map(|v| v.into_iter().filter(|e| !e.name.starts_with('.')).collect())
                }
                _ => droid::list_local(&path),
            };
            *slot.lock() = Some((path, r));
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) {
        let Some((p, r)) = self.slot.lock().take() else { return };
        if p != self.path {
            return;
        }
        self.loading = false;
        match r {
            Ok(mut list) => {
                list.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| natural(&a.name, &b.name)));
                self.selection.retain(|s| list.iter().any(|e| &e.path == s));
                self.items = list;
                self.error = None;
            }
            Err(e) => {
                self.items.clear();
                self.error = Some(e);
            }
        }
    }

    fn go(&mut self, ctx: &egui::Context, serial: Option<&str>, p: &str, record: bool) {
        let target = if self.side == Side::Phone { rpath::normalize(p) } else { p.to_string() };
        if record && target != self.path {
            self.history.push(self.path.clone());
        }
        self.path = target;
        self.selection.clear();
        self.items.clear();
        self.query.clear();
        self.error = None;
        self.load(ctx, serial);
        if self.side == Side::Pc {
            save_pc_path(&self.path);
        }
    }

    fn back(&mut self, ctx: &egui::Context, serial: Option<&str>) {
        if let Some(last) = self.history.pop() {
            self.go(ctx, serial, &last, false);
        }
    }

    fn up_path(&self) -> Option<String> {
        match self.side {
            Side::Phone => (self.path != "/").then(|| rpath::parent(&self.path)),
            Side::Pc => Path::new(&self.path).parent().map(|p| p.to_string_lossy().into_owned()),
        }
    }

    fn child(&self, name: &str) -> String {
        match self.side {
            Side::Phone => rpath::join(&self.path, name),
            Side::Pc => Path::new(&self.path).join(name).to_string_lossy().into_owned(),
        }
    }

    fn visible(&self) -> Vec<&Entry> {
        let q = self.query.trim().to_lowercase();
        self.items.iter().filter(|e| q.is_empty() || e.name.to_lowercase().contains(&q)).collect()
    }

    fn selected(&self) -> Vec<Entry> {
        self.items.iter().filter(|e| self.selection.contains(&e.path)).cloned().collect()
    }

    fn click(&mut self, item: &Entry, command: bool, shift: bool) {
        if command {
            if !self.selection.remove(&item.path) {
                self.selection.insert(item.path.clone());
            }
            self.anchor = Some(item.path.clone());
            return;
        }
        if shift && let Some(anchor) = &self.anchor {
            let list = self.visible();
            let a = list.iter().position(|e| &e.path == anchor);
            let b = list.iter().position(|e| e.path == item.path);
            if let (Some(a), Some(b)) = (a, b) {
                self.selection = list[a.min(b)..=a.max(b)].iter().map(|e| e.path.clone()).collect();
                return;
            }
        }
        self.selection = HashSet::from([item.path.clone()]);
        self.anchor = Some(item.path.clone());
    }
}

struct Clip {
    side: Side,
    items: Vec<Entry>,
    cut: bool,
}

enum Modal {
    Rename { side: Side, item: Entry, name: String, fresh: bool },
    NewFolder { side: Side, name: String, fresh: bool },
    Delete(Vec<Entry>),
}

enum Act {
    Open(Side, Entry),
    Copy(Side, Vec<Entry>),
    Cut(Side, Vec<Entry>),
    Paste(Side, Option<String>),
    Send(Side, Vec<Entry>),
    Delete(Side, Vec<Entry>),
    Rename(Side, Entry),
    NewFolder(Side),
    Go(Side, String),
    Back(Side),
    Reveal(String),
    DropFiles(Side, Vec<PathBuf>),
    DropItems(Side, Side, Vec<Entry>),
}

struct PageState {
    serial: Option<String>,
    pc: Pane,
    phone: Pane,
    active: Side,
    clip: Option<Clip>,
    modal: Option<Modal>,
    drag: Option<(Side, Vec<Entry>)>,
    revision: u64,
    loaded_for: Option<String>,
    pc_loaded: bool,
    demo: bool,
}

static PAGE: Mutex<Option<PageState>> = Mutex::new(None);

fn config_file() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("KomtrZ").join("android-pc-path.txt"))
}

fn save_pc_path(p: &str) {
    if let Some(f) = config_file() {
        let _ = std::fs::create_dir_all(f.parent().unwrap_or(Path::new(".")));
        let _ = std::fs::write(f, p);
    }
}

fn initial_pc_path() -> String {
    config_file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .map(|s| s.trim().to_string())
        .filter(|p| Path::new(p).is_dir())
        .or_else(|| dirs::home_dir().map(|h| h.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "/".into())
}

impl PageState {
    fn new() -> Self {
        Self {
            serial: None,
            pc: Pane::new(Side::Pc, initial_pc_path()),
            phone: Pane::new(Side::Phone, "/".into()),
            active: Side::Phone,
            clip: None,
            modal: None,
            drag: None,
            revision: 0,
            loaded_for: None,
            pc_loaded: false,
            demo: std::env::var_os("KOMTR_ANDROID_DEMO").is_some() && std::env::var("KOMTR_SOURCE").is_ok_and(|v| v == "mock"),
        }
    }

    fn pane(&mut self, side: Side) -> &mut Pane {
        match side {
            Side::Pc => &mut self.pc,
            Side::Phone => &mut self.phone,
        }
    }

    fn sync(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        if self.serial.as_ref().is_none_or(|s| !snap.sessions.iter().any(|x| &x.serial == s)) {
            self.serial =
                snap.sessions.iter().find(|x| x.status == Status::Ready).or_else(|| snap.sessions.first()).map(|x| x.serial.clone());
        }
        let ready = self.serial.as_ref().filter(|s| snap.sessions.iter().any(|x| &x.serial == *s && x.status == Status::Ready)).cloned();
        if ready != self.loaded_for {
            if ready.is_some() && ready.as_ref() != self.loaded_for.as_ref() {
                self.phone = Pane::new(Side::Phone, if self.demo { "/Internal storage/DCIM/Camera".into() } else { "/".into() });
                self.phone.load(ctx, ready.as_deref());
                if self.clip.as_ref().is_some_and(|c| c.side == Side::Phone) {
                    self.clip = None;
                }
            }
            self.loaded_for = ready.clone();
        }
        if !self.pc_loaded {
            self.pc_loaded = true;
            self.pc.load(ctx, None);
        }
        if snap.revision != self.revision {
            self.revision = snap.revision;
            self.phone.load(ctx, ready.as_deref());
            self.pc.load(ctx, None);
        }
        self.pc.poll();
        self.phone.poll();
        if self.demo
            && let (Some(serial), Some(first)) = (ready.as_deref(), self.phone.items.get(3).cloned())
        {
            self.demo = false;
            let picks: Vec<Entry> = self.phone.items.iter().skip(3).take(2).cloned().collect();
            self.phone.selection = picks.iter().map(|e| e.path.clone()).collect();
            self.clip = Some(Clip { side: Side::Phone, items: picks, cut: false });
            let mut videos: Vec<Entry> = self.phone.items.iter().filter(|e| e.name.ends_with(".mp4")).cloned().collect();
            if videos.is_empty() {
                videos.push(first);
            }
            droid::download(serial, videos, std::env::temp_dir(), false, false);
        }
    }
}

pub fn show(ui: &mut Ui, c: &mut Ctx) {
    let t = c.t;
    let ctx = ui.ctx().clone();
    droid::ensure_started(&ctx);
    let snap = droid::snapshot();
    let mut guard = PAGE.lock();
    let st = guard.get_or_insert_with(PageState::new);
    st.sync(&ctx, &snap);
    ui.spacing_mut().item_spacing.y = 14.0;
    let full_h = {
        let a = ui.available_height();
        if a.is_finite() && a < 1e5 { a } else { ui.clip_rect().bottom() - ui.cursor().top() - 28.0 }
    };

    if snap.sessions.len() > 1 {
        let names: Vec<String> = snap.sessions.iter().map(|s| s.device.name.clone()).collect();
        let opts: Vec<(usize, &str)> = names.iter().enumerate().map(|(i, n)| (i, n.as_str())).collect();
        let mut cur = snap.sessions.iter().position(|s| Some(&s.serial) == st.serial.as_ref()).unwrap_or(0);
        ui.horizontal(|ui| {
            if w::pill_picker(ui, &t, &mut cur, &opts, true) {
                st.serial = Some(snap.sessions[cur].serial.clone());
            }
        });
    }

    let session = st.serial.as_ref().and_then(|s| snap.sessions.iter().find(|x| &x.serial == s)).cloned();
    let transfers_h = transfer_height(&snap);
    let mut acts: Vec<Act> = vec![];

    match (&snap.bridge, &session) {
        (_, Some(s)) if s.status == Status::Ready => {
            if device_card(ui, &t, s) {
                droid::reconnect(&s.serial);
            }
            let used = ui.min_rect().height().min(full_h);
            let rest = full_h - used - 14.0 - if transfers_h > 0.0 { transfers_h + 14.0 } else { 0.0 };
            panes(ui, &t, st, s, rest.max(320.0), &mut acts);
        }
        (_, Some(s)) => session_card(ui, &t, s),
        (Bridge::Missing, None) => {
            match status_card(
                ui,
                &t,
                pr::TERMINAL_WINDOW,
                "Android platform tools are missing",
                "KomtrZ talks to the phone through adb.exe. Install Android SDK Platform-Tools, then put adb.exe on PATH or next to KomtrZ.exe.",
                false,
                &[("Get Platform-Tools", false), ("Try Again", true)],
            ) {
                Some(0) => droid::open_url("https://developer.android.com/tools/releases/platform-tools"),
                Some(1) => droid::retry(),
                _ => {}
            }
            setup_guide(ui, &t);
        }
        (Bridge::Failed(m), None) => {
            if status_card(ui, &t, pr::WARNING, "Couldn't start adb", m, false, &[("Try Again", true)]).is_some() {
                droid::retry();
            }
        }
        (Bridge::Starting, None) => {
            status_card(ui, &t, pr::USB, "Looking for phones", "", true, &[]);
        }
        (Bridge::Ready, None) => {
            status_card(
                ui,
                &t,
                pr::DEVICE_MOBILE_SLASH,
                "No phone connected",
                "Plug in an Android phone with USB debugging turned on.",
                false,
                &[],
            );
            setup_guide(ui, &t);
        }
    }

    if !snap.transfers.is_empty() {
        transfer_panel(ui, &t, &snap);
    }

    let serial = st.loaded_for.clone();
    if serial.is_some() {
        shortcuts(ui, st, &mut acts);
        drops(ui, st, &mut acts);
    } else {
        st.drag = None;
    }
    modal(ui, &t, st, serial.as_deref());
    for a in acts {
        apply(&ctx, c, st, serial.as_deref(), a);
    }
}

// ---------- actions ----------

fn toast_root(c: &mut Ctx) {
    c.toast = Some(("Open a folder on the phone first".into(), true));
}

fn paths(items: &[Entry]) -> Vec<PathBuf> {
    items.iter().map(|e| PathBuf::from(&e.path)).collect()
}

fn transfer(c: &mut Ctx, st: &mut PageState, serial: &str, items: Vec<Entry>, from: Side, to: Side, dir: &str, cut: bool) {
    if items.is_empty() {
        return;
    }
    match (from, to) {
        (Side::Pc, Side::Pc) => droid::local_paste(paths(&items), PathBuf::from(dir), cut),
        (Side::Pc, Side::Phone) => {
            if rpath::normalize(dir) == "/" {
                return toast_root(c);
            }
            droid::upload(serial, paths(&items), dir, cut)
        }
        (Side::Phone, Side::Phone) => {
            if rpath::normalize(dir) == "/" {
                return toast_root(c);
            }
            let existing: HashSet<String> = if rpath::normalize(dir) == st.phone.path {
                st.phone.items.iter().map(|e| e.name.clone()).collect()
            } else {
                HashSet::new()
            };
            droid::paste(serial, items, dir, cut, &existing)
        }
        (Side::Phone, Side::Pc) => droid::download(serial, items, PathBuf::from(dir), false, cut),
    }
}

fn apply(ctx: &egui::Context, c: &mut Ctx, st: &mut PageState, serial: Option<&str>, a: Act) {
    let Some(serial) = serial else { return };
    match a {
        Act::Open(side, item) => {
            if item.is_dir {
                st.pane(side).go(ctx, Some(serial), &item.path, true);
            } else if side == Side::Pc {
                droid::open_local(Path::new(&item.path));
            } else {
                droid::open_remote(serial, item);
            }
        }
        Act::Copy(side, items) | Act::Cut(side, items) if items.is_empty() => {
            let _ = side;
        }
        Act::Copy(side, items) => st.clip = Some(Clip { side, items, cut: false }),
        Act::Cut(side, items) => st.clip = Some(Clip { side, items, cut: true }),
        Act::Paste(side, dir) => {
            let target = dir.unwrap_or_else(|| st.pane(side).path.clone());
            if let Some(clip) = st.clip.take() {
                transfer(c, st, serial, clip.items.clone(), clip.side, side, &target, clip.cut);
                if !clip.cut {
                    st.clip = Some(clip);
                }
            }
        }
        Act::Send(side, items) => {
            let dir = st.pane(side.other()).path.clone();
            transfer(c, st, serial, items, side, side.other(), &dir, false);
        }
        Act::Delete(_, items) if items.is_empty() => {}
        Act::Delete(Side::Pc, items) => {
            droid::local_trash(paths(&items));
            st.pc.selection.clear();
        }
        Act::Delete(Side::Phone, items) => {
            if !st.phone.is_root() {
                st.phone.selection = items.iter().map(|e| e.path.clone()).collect();
                st.modal = Some(Modal::Delete(items));
            }
        }
        Act::Rename(side, item) => st.modal = Some(Modal::Rename { side, name: item.name.clone(), item, fresh: true }),
        Act::NewFolder(side) => st.modal = Some(Modal::NewFolder { side, name: "New Folder".into(), fresh: true }),
        Act::Go(side, p) => st.pane(side).go(ctx, Some(serial), &p, true),
        Act::Back(side) => st.pane(side).back(ctx, Some(serial)),
        Act::Reveal(p) => droid::reveal_local(Path::new(&p)),
        Act::DropFiles(side, urls) => {
            st.active = side;
            let target = st.pane(side).path.clone();
            if side == Side::Phone {
                if target == "/" {
                    return toast_root(c);
                }
                droid::upload(serial, urls, &target, false);
            } else {
                let here = PathBuf::from(&target);
                let fresh: Vec<PathBuf> = urls.into_iter().filter(|u| u.parent() != Some(here.as_path())).collect();
                droid::local_paste(fresh, here, false);
            }
        }
        Act::DropItems(from, on, items) => {
            st.active = on;
            let dir = st.pane(on).path.clone();
            let fresh: Vec<Entry> = items
                .into_iter()
                .filter(|e| match from {
                    Side::Phone => rpath::parent(&e.path) != dir || on != Side::Phone,
                    Side::Pc => Path::new(&e.path).parent() != Some(Path::new(&dir)) || on != Side::Pc,
                })
                .collect();
            transfer(c, st, serial, fresh, from, on, &dir, false);
        }
    }
}

fn valid_name(name: &str) -> bool {
    let bad: &[char] = if cfg!(windows) { &['/', '\\', ':', '*', '?', '"', '<', '>', '|'] } else { &['/'] };
    !name.trim().is_empty() && !name.contains(bad) && name != "." && name != ".."
}

fn modal(ui: &mut Ui, t: &Theme, st: &mut PageState, serial: Option<&str>) {
    let Some(m) = st.modal.as_mut() else { return };
    let mut close = false;
    let mut commit = false;
    let frame = Frame::new().fill(t.raised).corner_radius(14.0).inner_margin(Margin::same(22));
    egui::Modal::new(egui::Id::unique("android-modal")).frame(frame).show(ui.ctx(), |ui| {
        ui.set_width(340.0);
        ui.spacing_mut().item_spacing.y = 10.0;
        let (title, button, destructive) = match m {
            Modal::Rename { .. } => ("Rename".to_string(), "Rename", false),
            Modal::NewFolder { .. } => ("New Folder".to_string(), "Create", false),
            Modal::Delete(items) => (
                if items.len() == 1 {
                    format!("Delete \u{201C}{}\u{201D}?", items[0].name)
                } else {
                    format!("Delete {} items?", items.len())
                },
                "Delete",
                true,
            ),
        };
        w::text(ui, title, theme::semibold(16.0), t.ink);
        match m {
            Modal::Rename { name, fresh, .. } | Modal::NewFolder { name, fresh, .. } => {
                let r = Frame::new()
                    .fill(t.panel)
                    .corner_radius(8.0)
                    .stroke(Stroke::new(1.0, t.line))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.add(egui::TextEdit::singleline(name).font(theme::body(13.0)).frame(Frame::NONE).desired_width(f32::INFINITY))
                    })
                    .inner;
                if *fresh {
                    r.request_focus();
                    if let Some(mut s) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                        let end = name.rfind('.').filter(|i| *i > 0).unwrap_or(name.chars().count());
                        let end = name[..end.min(name.len())].chars().count();
                        s.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                            egui::text::CCursor::new(0),
                            egui::text::CCursor::new(end),
                        )));
                        s.store(ui.ctx(), r.id);
                    }
                    *fresh = false;
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    commit = true;
                }
            }
            Modal::Delete(_) => {
                w::text(ui, "The files are deleted from the phone for good.", theme::body(13.0), t.ink_soft);
            }
        }
        ui.add_space(6.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if w::pill_button(ui, t, button, None, true, destructive, true).clicked() {
                commit = true;
            }
            if w::pill_button(ui, t, "Cancel", None, false, false, true).clicked() {
                close = true;
            }
        });
    });
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        close = true;
    }
    if commit && let (Some(m), Some(serial)) = (st.modal.take(), serial) {
        match m {
            Modal::Rename { side, item, name, .. } => {
                let name = name.trim().to_string();
                if valid_name(&name) && name != item.name {
                    match side {
                        Side::Pc => droid::local_rename(PathBuf::from(&item.path), &name),
                        Side::Phone => droid::rename(serial, item, &name),
                    }
                }
            }
            Modal::NewFolder { side, name, .. } => {
                let name = name.trim().to_string();
                if valid_name(&name) {
                    let p = st.pane(side).child(&name);
                    match side {
                        Side::Pc => droid::local_mkdir(PathBuf::from(p)),
                        Side::Phone if !st.phone.is_root() => droid::mkdir(serial, &p),
                        Side::Phone => {}
                    }
                }
            }
            Modal::Delete(items) => {
                droid::delete(serial, items);
                st.phone.selection.clear();
            }
        }
    }
    if close {
        st.modal = None;
    }
}

fn shortcuts(ui: &mut Ui, st: &mut PageState, acts: &mut Vec<Act>) {
    if st.modal.is_some() || ui.ctx().text_edit_focused() {
        return;
    }
    let side = st.active;
    let events = ui.input(|i| i.events.clone());
    for e in events {
        match e {
            Event::Copy => acts.push(Act::Copy(side, st.pane(side).selected())),
            Event::Cut => acts.push(Act::Cut(side, st.pane(side).selected())),
            Event::Paste(_) => acts.push(Act::Paste(side, None)),
            Event::Key { key: Key::A, pressed: true, modifiers, .. } if modifiers.command => {
                let p = st.pane(side);
                p.selection = p.visible().iter().map(|e| e.path.clone()).collect();
            }
            Event::Key { key: Key::Delete, pressed: true, .. } => acts.push(Act::Delete(side, st.pane(side).selected())),
            Event::Key { key: Key::Backspace, pressed: true, modifiers, .. } if modifiers.command => {
                acts.push(Act::Delete(side, st.pane(side).selected()))
            }
            _ => {}
        }
    }
}

fn pane_rects(ui: &Ui) -> Option<(Rect, Rect)> {
    ui.ctx().data(|d| d.get_temp::<(Rect, Rect)>(egui::Id::unique("android-pane-rects")))
}

fn drops(ui: &mut Ui, st: &mut PageState, acts: &mut Vec<Act>) {
    let Some((pc, phone)) = pane_rects(ui) else { return };
    let (pos, released, dropped) = ui.input(|i| {
        (
            i.pointer.latest_pos(),
            !i.pointer.primary_down(),
            i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect::<Vec<PathBuf>>(),
        )
    });
    let under = pos.and_then(|p| {
        if pc.contains(p) {
            Some(Side::Pc)
        } else if phone.contains(p) {
            Some(Side::Phone)
        } else {
            None
        }
    });
    if !dropped.is_empty() {
        acts.push(Act::DropFiles(under.unwrap_or(st.active), dropped));
    }
    if let (Some((_, items)), Some(p)) = (&st.drag, pos)
        && !released
    {
        let t = Theme::new(ui.visuals().dark_mode, 0, false);
        let label = if items.len() == 1 { items[0].name.clone() } else { format!("{} items", items.len()) };
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("android-drag")));
        let g = painter.layout_no_wrap(label, theme::medium(12.0), t.ink);
        let r = Rect::from_min_size(p + vec2(14.0, 10.0), vec2(g.size().x + 40.0, 28.0));
        painter.rect_filled(r, 8.0, t.raised);
        painter.rect_stroke(r, 8.0, Stroke::new(1.0, t.line), StrokeKind::Inside);
        let (ig, ic, _) = file_icon(&t, &items[0].name, items.len() == 1 && items[0].is_dir);
        glyph_fill(
            &painter,
            pos2(r.left() + 16.0, r.center().y),
            if items.len() > 1 { pf::FILES } else { ig },
            15.0,
            if items.len() > 1 { t.ink_soft } else { ic },
        );
        painter.galley(pos2(r.left() + 30.0, r.center().y - g.size().y / 2.0), g, t.ink);
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    }
    if released
        && let Some((from, items)) = st.drag.take()
        && let Some(on) = under
        && on != from
    {
        acts.push(Act::DropItems(from, on, items));
    }
}

// ---------- device card ----------

fn panel<R>(ui: &mut Ui, t: &Theme, pad: f32, content: impl FnOnce(&mut Ui) -> R) -> R {
    let w = ui.available_width();
    Frame::new()
        .fill(t.panel)
        .corner_radius(theme::RADIUS)
        .inner_margin(Margin::same(pad as i8))
        .show(ui, |ui| {
            ui.set_width(w - pad * 2.0);
            content(ui)
        })
        .inner
}

fn glyph(p: &Painter, c: Pos2, g: &str, size: f32, color: Color32) {
    p.text(c, Align2::CENTER_CENTER, g, theme::icon(size), color);
}

fn glyph_fill(p: &Painter, c: Pos2, g: &str, size: f32, color: Color32) {
    p.text(c, Align2::CENTER_CENTER, g, theme::icon_fill(size), color);
}

fn model_line(d: &droid::Device) -> Option<String> {
    match (&d.model, &d.model_code) {
        (Some(m), Some(c)) if m != c => Some(format!("{m} - {c}")),
        (Some(m), _) => Some(m.clone()),
        (None, Some(c)) if c != &d.name => Some(c.clone()),
        _ => None,
    }
}

fn device_card(ui: &mut Ui, t: &Theme, s: &Session) -> bool {
    let d = &s.device;
    let mut reconnect = false;
    panel(ui, t, 16.0, |ui| {
        ui.spacing_mut().item_spacing.y = 14.0;
        let w = ui.available_width();
        let (row, _) = ui.allocate_exact_size(vec2(w, 48.0), Sense::hover());
        let p = ui.painter().clone();
        let ib = Rect::from_min_size(row.min, vec2(48.0, 48.0));
        p.rect_filled(ib, 12.0, t.raised);
        glyph(&p, ib.center(), pr::DEVICE_MOBILE, 26.0, t.ink);

        let btn = Rect::from_min_size(pos2(row.right() - 30.0, row.center().y - 15.0), vec2(30.0, 30.0));
        let mut bui = ui.new_child(UiBuilder::new().max_rect(btn));
        if sq_button(&mut bui, t, pr::ARROW_CLOCKWISE, 30.0, false, true, "Reconnect").clicked() {
            reconnect = true;
        }

        let x = ib.right() + 16.0;
        let max = btn.left() - 16.0 - x;
        let name = middle(&p, &d.name, theme::medium(20.0), max * 0.7, t.ink);
        let name_w = name.size().x;
        let name_h = name.size().y;
        p.galley(pos2(x, row.top() + 1.0), name, t.ink);
        if let Some(sub) = model_line(d) {
            let g = middle(&p, &sub, theme::body(12.0), (max - name_w - 10.0).max(40.0), t.ink_soft);
            p.galley(pos2(x + name_w + 10.0, row.top() + 1.0 + name_h * 0.78 - g.size().y * 0.78), g, t.ink_soft);
        }
        let tags = Rect::from_min_size(pos2(x, row.top() + 30.0), vec2(max, 18.0));
        let mut tui = ui.new_child(UiBuilder::new().max_rect(tags).layout(Layout::left_to_right(Align::Center)));
        tui.spacing_mut().item_spacing.x = 6.0;
        w::tag(&mut tui, t, &d.mode, if d.mode == "ADB" { w::Tone::Good } else { w::Tone::Neutral }, None);
        if let Some(a) = &d.android {
            w::tag(&mut tui, t, &format!("Android {a}"), w::Tone::Neutral, None);
        }
        if let Some(b) = d.battery {
            w::tag(&mut tui, t, &format!("{b}%"), if b <= 20 { w::Tone::Warn } else { w::Tone::Neutral }, None);
        }

        let (srow, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
        if d.storages.is_empty() {
            p.text(pos2(srow.left(), srow.top() + 8.0), Align2::LEFT_CENTER, "Reading storage", theme::body(12.0), t.ink_faint);
        }
        let n = d.storages.len().max(1) as f32;
        let cw = (w - 24.0 * (n - 1.0)) / n;
        for (i, s) in d.storages.iter().enumerate() {
            let r = Rect::from_min_size(pos2(srow.left() + i as f32 * (cw + 24.0), srow.top()), vec2(cw, 34.0));
            let free = format!("{} free", fmt::bytes(s.free as f64));
            let fg = p.layout_no_wrap(free, theme::mono(11.0), t.ink_faint);
            let fw = fg.size().x;
            p.galley(pos2(r.right() - fw, r.top() + 8.0 - fg.size().y / 2.0), fg, t.ink_faint);
            let ng = middle(&p, &s.name, theme::medium(12.0), cw - fw - 12.0, t.ink);
            p.galley(pos2(r.left(), r.top() + 8.0 - ng.size().y / 2.0), ng, t.ink);
            let mut mui = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(pos2(r.left(), r.top() + 22.0), vec2(cw, 12.0))));
            let used = if s.total > 0 { (s.total - s.free.min(s.total)) as f64 / s.total as f64 } else { 0.0 };
            w::segmented_ticks(&mut mui, t, &[(used, t.tint(Measure::Disk))], 40, 12.0);
        }
    });
    reconnect
}

// ---------- status cards ----------

fn centered_text(ui: &mut Ui, text: &str, font: FontId, color: Color32, max_w: f32) {
    let mut job = LayoutJob::single_section(text.to_string(), TextFormat { font_id: font, color, ..Default::default() });
    job.wrap.max_width = max_w.min(ui.available_width());
    job.halign = Align::Center;
    let g = ui.painter().layout_job(job);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
    ui.painter().galley(pos2(r.center().x, r.top()), g, color);
}

fn status_card(ui: &mut Ui, t: &Theme, icon: &str, title: &str, detail: &str, spinning: bool, buttons: &[(&str, bool)]) -> Option<usize> {
    let mut hit = None;
    panel(ui, t, 18.0, |ui| {
        ui.spacing_mut().item_spacing.y = 12.0;
        ui.add_space(30.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
        glyph(ui.painter(), r.center(), icon, 34.0, t.ink_soft);
        centered_text(ui, title, theme::medium(17.0), t.ink, 600.0);
        if !detail.is_empty() {
            centered_text(ui, detail, theme::body(13.0), t.ink_soft, 460.0);
        }
        if spinning {
            ui.vertical_centered(|ui| ui.add(egui::Spinner::new().size(16.0).color(t.ink_soft)));
        }
        if !buttons.is_empty() {
            let widths: f32 =
                buttons.iter().map(|(l, _)| ui.painter().layout_no_wrap(l.to_string(), theme::medium(12.0), t.ink).size().x + 28.0).sum();
            let total = widths + 10.0 * (buttons.len() as f32 - 1.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.add_space(((ui.available_width() - total) / 2.0).max(0.0));
                for (i, (label, prominent)) in buttons.iter().enumerate() {
                    if w::pill_button(ui, t, label, None, *prominent, false, true).clicked() {
                        hit = Some(i);
                    }
                }
            });
        }
        ui.add_space(18.0);
    });
    hit
}

fn session_card(ui: &mut Ui, t: &Theme, s: &Session) {
    let name = s.device.name.as_str();
    match &s.status {
        Status::Authorize => {
            status_card(
                ui,
                t,
                pr::HAND_TAP,
                "Allow USB debugging on the phone",
                "Unlock the phone, tick Always allow from this computer, then tap Allow.",
                false,
                &[],
            );
        }
        Status::Unlock => {
            status_card(
                ui,
                t,
                pr::LOCK_OPEN,
                "Unlock the phone",
                "Android shows its storage only while the phone is unlocked. On the phone, choose File transfer for the USB connection.",
                false,
                &[],
            );
        }
        Status::Connecting => {
            status_card(ui, t, pr::PLUG, "Connecting to the phone", name, true, &[]);
        }
        Status::Failed(msg) => {
            if status_card(ui, t, pr::WARNING, "Couldn't connect to the phone", msg, false, &[("Try Again", true)]).is_some() {
                droid::reconnect(&s.serial);
            }
        }
        Status::Disconnected | Status::Ready => {
            status_card(ui, t, pr::PLUGS, "The phone was disconnected", name, false, &[]);
        }
    }
}

fn setup_guide(ui: &mut Ui, t: &Theme) {
    panel(ui, t, 18.0, |ui| {
        ui.spacing_mut().item_spacing.y = 10.0;
        w::mono_label(ui, "Fast and stable: USB debugging", t.ink_soft);
        step(ui, t, 1, "On the phone, open Settings > About phone > Software information and tap Build number 7 times.");
        step(ui, t, 2, "Open Developer options and turn on USB debugging.");
        step(ui, t, 3, "Plug the phone in, tick Always allow from this computer and tap Allow.");
        ui.add_space(6.0);
        w::mono_label(ui, "On this PC", t.ink_soft);
        step(
            ui,
            t,
            4,
            "KomtrZ uses adb.exe from Android SDK Platform-Tools. Put it on PATH, in %LOCALAPPDATA%\\Android\\Sdk\\platform-tools or next to KomtrZ.exe.",
        );
        step(
            ui,
            t,
            5,
            "If the phone doesn't show up, install its USB driver, for example the Google USB Driver for Pixel or the Samsung Android USB Driver for Galaxy.",
        );
    });
}

fn step(ui: &mut Ui, t: &Theme, n: usize, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 10.0, t.well);
        ui.painter().text(r.center(), Align2::CENTER_CENTER, n.to_string(), theme::medium(12.0), t.ink);
        ui.add_space(0.0);
        ui.vertical(|ui| {
            ui.add_space(2.0);
            ui.add(egui::Label::new(egui::RichText::new(text).font(theme::body(12.0)).color(t.ink_soft)).wrap());
        });
    });
}

// ---------- transfers ----------

fn transfer_height(snap: &Snapshot) -> f32 {
    if snap.transfers.is_empty() {
        return 0.0;
    }
    let n = snap.transfers.len().min(30) as f32;
    let content = (n * 20.0 + (n - 1.0) * 8.0).min(110.0);
    18.0 * 2.0 + 20.0 + 14.0 + content
}

fn transfer_panel(ui: &mut Ui, t: &Theme, snap: &Snapshot) {
    panel(ui, t, 18.0, |ui| {
        ui.spacing_mut().item_spacing.y = 14.0;
        ui.horizontal(|ui| {
            w::mono_label(ui, "Transfers", t.ink_soft);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let r =
                    ui.add(egui::Label::new(egui::RichText::new("Clear").font(theme::body(12.0)).color(t.ink_soft)).sense(Sense::click()));
                if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    droid::clear_finished();
                }
            });
        });
        egui::ScrollArea::vertical().id_salt("android-transfers").max_height(110.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            for tr in snap.transfers.iter().take(30) {
                transfer_row(ui, t, tr);
            }
        });
    });
}

fn transfer_row(ui: &mut Ui, t: &Theme, tr: &droid::Transfer) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
    let p = ui.painter().clone();
    let cy = r.center().y;
    let icon = match tr.kind {
        Kind::Upload => pr::ARROW_CIRCLE_UP,
        Kind::Download => pr::ARROW_CIRCLE_DOWN,
        Kind::Copy => pr::COPY,
        Kind::Move => pr::ARROW_CIRCLE_RIGHT,
        Kind::Delete => pr::TRASH,
    };
    glyph(&p, pos2(r.left() + 9.0, cy), icon, 15.0, t.ink_soft);
    let title = middle(&p, &tr.title, theme::body(12.0), 220.0, t.ink);
    p.galley(pos2(r.left() + 28.0, cy - title.size().y / 2.0), title, t.ink);
    let mut right = r.right();
    if tr.active() {
        let br = Rect::from_center_size(pos2(right - 8.0, cy), vec2(18.0, 18.0));
        let resp = ui.interact(br, ui.scope_id().with(("cancel", tr.id)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        glyph_fill(&p, br.center(), pf::X_CIRCLE, 15.0, if resp.hovered() { t.ink_soft } else { t.ink_faint });
        if resp.clicked() {
            droid::cancel(tr.id);
        }
        right -= 26.0;
    }
    if tr.state == TState::Running && tr.total > 0 {
        let s = format!("{} / {}  {}", fmt::bytes(tr.done as f64), fmt::bytes(tr.total as f64), fmt::rate(tr.speed));
        let g = p.layout_no_wrap(s, theme::mono(11.0), t.ink_faint);
        right -= g.size().x;
        p.galley(pos2(right, cy - g.size().y / 2.0), g, t.ink_faint);
        right -= 10.0;
    }
    let mid = Rect::from_min_max(pos2(r.left() + 28.0 + 220.0 + 10.0, r.top()), pos2(right, r.bottom()));
    match &tr.state {
        TState::Running if tr.total > 0 => {
            let bar = Rect::from_min_size(pos2(mid.left(), cy - 2.5), vec2(mid.width().max(10.0), 5.0));
            p.rect_filled(bar, 2.5, alpha(t.ink_ghost, 0.6));
            p.rect_filled(Rect::from_min_size(bar.min, vec2((bar.width() * tr.fraction() as f32).max(5.0), 5.0)), 2.5, t.accent);
        }
        TState::Running | TState::Waiting => {
            let sr = Rect::from_min_size(pos2(mid.left(), cy - 6.0), vec2(12.0, 12.0));
            ui.new_child(UiBuilder::new().max_rect(sr)).add(egui::Spinner::new().size(12.0).color(t.ink_faint));
        }
        TState::Done => {
            p.text(pos2(mid.left(), cy), Align2::LEFT_CENTER, "Done", theme::body(12.0), t.accent_deep);
        }
        TState::Cancelled => {
            p.text(pos2(mid.left(), cy), Align2::LEFT_CENTER, "Cancelled", theme::body(12.0), t.ink_faint);
        }
        TState::Failed(msg) => {
            let g = middle(&p, msg.lines().next().unwrap_or(""), theme::body(12.0), mid.width().max(40.0), t.danger);
            p.galley(pos2(mid.left(), cy - g.size().y / 2.0), g, t.danger);
        }
    }
}

// ---------- file panes ----------

fn panes(ui: &mut Ui, t: &Theme, st: &mut PageState, s: &Session, height: f32, acts: &mut Vec<Act>) {
    let w = ui.available_width();
    let (area, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    let pw = (w - 12.0) / 2.0;
    let pc = Rect::from_min_size(area.min, vec2(pw, height));
    let phone = Rect::from_min_size(pos2(area.left() + pw + 12.0, area.top()), vec2(pw, height));
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("android-pane-rects"), (pc, phone)));
    let name = s.device.name.clone();
    let press = ui.input(|i| (i.pointer.any_pressed()).then(|| i.pointer.interact_pos()).flatten());
    if let Some(p) = press {
        if pc.contains(p) {
            st.active = Side::Pc;
        } else if phone.contains(p) {
            st.active = Side::Phone;
        }
    }
    file_pane(ui, t, st, Side::Pc, pc, "This PC", pr::DESKTOP, &format!("Copy to {name}"), acts);
    file_pane(ui, t, st, Side::Phone, phone, &name, pr::DEVICE_MOBILE, "Copy to PC", acts);
}

fn sq_button(ui: &mut Ui, t: &Theme, g: &str, size: f32, active: bool, enabled: bool, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), if enabled { Sense::click() } else { Sense::hover() });
    let dim = if enabled { 1.0 } else { 0.4 };
    let fill = if active {
        t.selected
    } else if resp.hovered() && enabled {
        alpha(t.raised, 0.7)
    } else {
        t.raised
    };
    ui.painter().rect_filled(rect, size * 0.3, alpha(fill, dim));
    glyph(ui.painter(), rect.center(), g, size * 0.5, alpha(if active { t.inverse } else { t.ink }, dim));
    let resp = if enabled { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
    if tip.is_empty() { resp } else { resp.on_hover_text(tip) }
}

fn file_pane(
    ui: &mut Ui,
    t: &Theme,
    st: &mut PageState,
    side: Side,
    rect: Rect,
    title: &str,
    icon: &str,
    send_title: &str,
    acts: &mut Vec<Act>,
) {
    let active = st.active == side;
    let clip_here = st
        .clip
        .as_ref()
        .filter(|c| c.side == side)
        .map(|c| (c.items.len(), c.cut, c.items.iter().map(|e| e.path.clone()).collect::<HashSet<_>>()));
    let has_clip = st.clip.is_some();
    let drop_target = {
        let hovering_files = ui.input(|i| !i.raw.hovered_files.is_empty());
        let pos = ui.input(|i| i.pointer.latest_pos());
        let over = pos.is_some_and(|p| rect.contains(p));
        (hovering_files && (over || (pos.is_none() && active))) || (st.drag.as_ref().is_some_and(|(from, _)| *from != side) && over)
    };
    let pane = match side {
        Side::Pc => &mut st.pc,
        Side::Phone => &mut st.phone,
    };
    let read_only = pane.is_root();
    let p = ui.painter_at(rect);
    p.rect_filled(rect, theme::RADIUS, t.panel);

    let header = Rect::from_min_size(rect.min, vec2(rect.width(), 44.0));
    let bar = Rect::from_min_size(pos2(rect.left(), header.bottom()), vec2(rect.width(), 36.0));
    let footer = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 28.0), rect.max);
    let list = Rect::from_min_max(pos2(rect.left(), bar.bottom()), pos2(rect.right(), footer.top()));

    let mut hui = ui.new_child(UiBuilder::new().max_rect(header.shrink2(vec2(12.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
    hui.spacing_mut().item_spacing.x = 6.0;
    let (ir, _) = hui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
    glyph(hui.painter(), ir.center(), icon, 15.0, t.ink_soft);
    let selected = pane.selected();
    let has_sel = !selected.is_empty();
    hui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let send = if side == Side::Pc { pr::ARROW_SQUARE_RIGHT } else { pr::ARROW_SQUARE_LEFT };
        if sq_button(ui, t, send, 28.0, has_sel, has_sel, send_title).clicked() {
            acts.push(Act::Send(side, selected.clone()));
        }
        if sq_button(ui, t, pr::TRASH, 28.0, false, has_sel && !read_only, "Delete").clicked() {
            acts.push(Act::Delete(side, selected.clone()));
        }
        if sq_button(ui, t, pr::CLIPBOARD, 28.0, has_clip, !read_only, "Paste").clicked() {
            acts.push(Act::Paste(side, None));
        }
        if sq_button(ui, t, pr::SCISSORS, 28.0, false, has_sel && !read_only, "Cut").clicked() {
            acts.push(Act::Cut(side, selected.clone()));
        }
        if sq_button(ui, t, pr::COPY, 28.0, false, has_sel, "Copy").clicked() {
            acts.push(Act::Copy(side, selected.clone()));
        }
        if sq_button(ui, t, pr::FOLDER_PLUS, 28.0, false, !read_only, "New Folder").clicked() {
            acts.push(Act::NewFolder(side));
        }
        ui.add_space(8.0);
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let g = middle(ui.painter(), title, theme::medium(13.0), ui.available_width(), t.ink);
            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter().galley(r.min, g, t.ink);
        });
    });

    path_bar(ui, t, pane, bar, title, acts);
    p.line_segment([pos2(bar.left(), bar.bottom() - 0.5), pos2(bar.right(), bar.bottom() - 0.5)], Stroke::new(1.0, t.line));

    if drop_target {
        p.rect_filled(list, 0.0, alpha(t.accent, 0.08));
    }
    let bg = ui.interact(list, ui.scope_id().with(("android-list-bg", side)), Sense::click());
    if bg.clicked() {
        pane.selection.clear();
    }
    let visible: Vec<Entry> = pane.visible().into_iter().cloned().collect();
    let mut lui = ui.new_child(UiBuilder::new().max_rect(list.shrink(6.0)).layout(Layout::top_down(Align::Min)));
    lui.set_clip_rect(list.intersect(ui.clip_rect()));
    let show_date = rect.width() > 460.0;
    let modifiers = ui.input(|i| i.modifiers);
    let mut clicked: Option<Entry> = None;
    let mut drag_start: Option<Vec<Entry>> = None;
    egui::ScrollArea::vertical().id_salt(("android-pane", side as u8)).auto_shrink([false, false]).show_rows(
        &mut lui,
        30.0,
        visible.len(),
        |ui, range| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for item in &visible[range] {
                let is_sel = pane.selection.contains(&item.path);
                let is_cut = clip_here.as_ref().is_some_and(|(_, cut, set)| *cut && set.contains(&item.path));
                let resp = file_row(ui, t, item, is_sel, is_cut, read_only, show_date);
                let targets = if is_sel { pane.selected() } else { vec![item.clone()] };
                if resp.double_clicked() {
                    acts.push(Act::Open(side, item.clone()));
                } else if resp.clicked() {
                    clicked = Some(item.clone());
                }
                if resp.drag_started() {
                    drag_start = Some(targets.clone());
                }
                resp.context_menu(|ui| {
                    ui.set_min_width(190.0);
                    let open = if item.is_dir || side == Side::Pc { "Open" } else { "Open on PC" };
                    if ui.button(open).clicked() {
                        acts.push(Act::Open(side, item.clone()));
                    }
                    if side == Side::Pc && ui.button("Show in Explorer").clicked() {
                        acts.push(Act::Reveal(item.path.clone()));
                    }
                    ui.separator();
                    if ui.button(send_title).clicked() {
                        acts.push(Act::Send(side, targets.clone()));
                    }
                    if ui.button("Copy").clicked() {
                        acts.push(Act::Copy(side, targets.clone()));
                    }
                    if !read_only && ui.button("Cut").clicked() {
                        acts.push(Act::Cut(side, targets.clone()));
                    }
                    if has_clip && item.is_dir && ui.button("Paste into Folder").clicked() {
                        acts.push(Act::Paste(side, Some(item.path.clone())));
                    }
                    if !read_only {
                        ui.separator();
                        if ui.button("Rename").clicked() {
                            acts.push(Act::Rename(side, item.clone()));
                        }
                        let del = if side == Side::Pc { "Move to Recycle Bin" } else { "Delete" };
                        if ui.button(egui::RichText::new(del).color(t.danger)).clicked() {
                            acts.push(Act::Delete(side, targets.clone()));
                        }
                    }
                });
            }
        },
    );
    if let Some(item) = clicked {
        pane.click(&item, modifiers.command, modifiers.shift);
    }

    let center = list.center();
    if pane.loading && pane.items.is_empty() {
        let mut sui = ui.new_child(UiBuilder::new().max_rect(Rect::from_center_size(center, vec2(16.0, 16.0))));
        sui.add(egui::Spinner::new().size(16.0).color(t.ink_faint));
    } else if let Some(e) = &pane.error {
        empty(ui, t, list, pr::WARNING, "Couldn't read this folder", e);
    } else if pane.items.is_empty() && !pane.loading {
        empty(ui, t, list, pr::FOLDER_OPEN, "This folder is empty", "Drop files here to copy them.");
    }

    p.line_segment([pos2(footer.left(), footer.top() + 0.5), pos2(footer.right(), footer.top() + 0.5)], Stroke::new(1.0, t.line));
    let mut x = footer.left() + 14.0;
    let cy = footer.center().y;
    let n = visible.len();
    let mut put = |s: String, color: Color32| {
        let g = p.layout_no_wrap(s, theme::mono(11.0), color);
        let wd = g.size().x;
        p.galley(pos2(x, cy - g.size().y / 2.0), g, color);
        x += wd + 10.0;
    };
    put(format!("{n} {}", if n == 1 { "item" } else { "items" }), t.ink_faint);
    if !pane.selection.is_empty() {
        put(format!("{} selected", pane.selection.len()), t.ink_soft);
    }
    if let Some((count, cut, _)) = &clip_here {
        put(format!("{count} {}, ready to paste", if *cut { "cut" } else { "copied" }), t.accent_deep);
    }
    if pane.loading && !pane.items.is_empty() {
        let mut sui = ui.new_child(UiBuilder::new().max_rect(Rect::from_center_size(pos2(footer.right() - 20.0, cy), vec2(10.0, 10.0))));
        sui.add(egui::Spinner::new().size(10.0).color(t.ink_faint));
    }

    if active {
        ui.painter().rect_stroke(rect, theme::RADIUS, Stroke::new(1.5, alpha(t.accent, 0.55)), StrokeKind::Inside);
    }
    if let Some(items) = drag_start {
        st.drag = Some((side, items));
    }
}

fn empty(ui: &mut Ui, t: &Theme, area: Rect, icon: &str, title: &str, detail: &str) {
    let mut eui = ui.new_child(UiBuilder::new().max_rect(area.shrink(16.0)).layout(Layout::top_down(Align::Center)));
    eui.add_space(((area.height() - 32.0 - 110.0) / 2.0).max(0.0));
    eui.spacing_mut().item_spacing.y = 10.0;
    let (r, _) = eui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
    glyph(eui.painter(), r.center(), icon, 26.0, t.ink_faint);
    centered_text(&mut eui, title, theme::medium(13.0), t.ink, 360.0);
    if !detail.is_empty() {
        centered_text(&mut eui, detail, theme::body(12.0), t.ink_soft, 360.0);
    }
}

fn file_row(ui: &mut Ui, t: &Theme, item: &Entry, selected: bool, cut: bool, root: bool, show_date: bool) -> egui::Response {
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click_and_drag());
    let p = ui.painter();
    if selected {
        p.rect_filled(r, 9.0, t.raised);
    } else if resp.hovered() {
        p.rect_filled(r, 9.0, alpha(t.raised, 0.55));
    }
    if selected {
        p.rect_filled(Rect::from_center_size(pos2(r.left() + 3.5, r.center().y), vec2(3.0, 14.0)), 1.5, t.accent);
    }
    let k = if cut { 0.45 } else { 1.0 };
    let cy = r.center().y;
    let (g, color, filled) = file_icon(t, &item.name, item.is_dir);
    let ic = pos2(r.left() + 18.0, cy);
    if filled {
        glyph_fill(p, ic, g, 19.0, alpha(color, k));
    } else {
        glyph(p, ic, g, 19.0, alpha(color, k));
    }
    let mut right = r.right() - 8.0;
    if show_date {
        let date = if root { String::new() } else { date_str(item.modified) };
        let dg = p.layout_no_wrap(date, theme::mono(11.0), t.ink_faint);
        p.galley(pos2(right - dg.size().x, cy - dg.size().y / 2.0), dg, alpha(t.ink_faint, k));
        right -= 112.0 + 9.0;
    }
    let size = if item.is_dir { "-".to_string() } else { fmt::bytes(item.size as f64) };
    let sg = p.layout_no_wrap(size, theme::mono(11.0), t.ink_soft);
    p.galley(pos2(right - sg.size().x, cy - sg.size().y / 2.0), sg, alpha(t.ink_soft, k));
    right -= 70.0 + 8.0;
    let x = r.left() + 8.0 + 20.0 + 9.0;
    let ng = middle(p, &item.name, theme::body(13.0), (right - x).max(20.0), t.ink);
    p.galley(pos2(x, cy - ng.size().y / 2.0), ng, alpha(t.ink, k));
    resp
}

fn file_icon(t: &Theme, name: &str, dir: bool) -> (&'static str, Color32, bool) {
    if dir {
        return (pf::FOLDER, theme::hex(0xF2B940), true);
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "heif" | "bmp" | "dng" | "tif" | "tiff" | "svg" => {
            (pf::FILE_IMAGE, theme::hex(0x3E8BF0), true)
        }
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "3gp" | "m4v" | "ts" => (pf::FILE_VIDEO, theme::hex(0x8E6CF2), true),
        "mp3" | "m4a" | "flac" | "wav" | "ogg" | "opus" | "aac" | "amr" => (pf::FILE_AUDIO, theme::hex(0xE66AA6), true),
        "pdf" => (pf::FILE_PDF, theme::hex(0xE5484D), true),
        "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "xz" | "bz2" => (pf::FILE_ZIP, theme::hex(0xB8873B), true),
        "apk" | "apks" | "xapk" => (pf::ANDROID_LOGO, theme::hex(0x3DDC84), true),
        "doc" | "docx" | "odt" | "rtf" => (pf::FILE_DOC, theme::hex(0x2F6FD6), true),
        "xls" | "xlsx" | "ods" | "csv" => (pf::FILE_XLS, theme::hex(0x2FA56A), true),
        "ppt" | "pptx" | "odp" => (pf::FILE_PPT, theme::hex(0xE0703A), true),
        "txt" | "md" | "log" | "json" | "xml" | "ini" | "cfg" => (pf::FILE_TEXT, t.ink_soft, true),
        _ => (pf::FILE, t.ink_faint, true),
    }
}

fn path_bar(ui: &mut Ui, t: &Theme, pane: &mut Pane, bar: Rect, title: &str, acts: &mut Vec<Act>) {
    let side = pane.side;
    let mut b = ui.new_child(UiBuilder::new().max_rect(bar.shrink2(vec2(10.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
    b.spacing_mut().item_spacing.x = 6.0;
    if side == Side::Pc {
        let (r, resp) = b.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
        if resp.hovered() {
            b.painter().rect_filled(r, 8.0, alpha(t.ink_ghost, 0.45));
        }
        glyph(b.painter(), r.center(), pr::SIDEBAR, 14.0, t.ink);
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Places");
        egui::Popup::menu(&resp).show(|ui| {
            ui.set_min_width(180.0);
            for (name, path) in places() {
                if ui.button(name).clicked() {
                    acts.push(Act::Go(side, path));
                }
            }
        });
    }
    if sq_button(&mut b, t, pr::CARET_LEFT, 26.0, false, !pane.history.is_empty(), "Back").clicked() {
        acts.push(Act::Back(side));
    }
    let up = pane.up_path();
    if sq_button(&mut b, t, pr::ARROW_UP, 26.0, false, up.is_some(), "Enclosing folder").clicked()
        && let Some(u) = up
    {
        acts.push(Act::Go(side, u));
    }
    b.add_space(2.0);
    b.with_layout(Layout::right_to_left(Align::Center), |ui| {
        w::search_field(ui, t, &mut pane.query, "Search", 140.0);
        ui.add_space(6.0);
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let all = crumbs(pane, title);
            let shown = if all.len() > 3 { &all[all.len() - 3..] } else { &all[..] };
            let chevron = |ui: &mut Ui| {
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
                glyph(ui.painter(), r.center(), pr::CARET_RIGHT, 9.5, t.ink_faint);
            };
            if all.len() > 3 {
                w::text(ui, "...", theme::body(12.0), t.ink_faint);
                chevron(ui);
            }
            let avail = ui.available_width();
            let natural_w: f32 =
                shown.iter().map(|(l, _)| ui.painter().layout_no_wrap(l.clone(), theme::body(12.0), t.ink).size().x + 16.0).sum();
            let budget = if natural_w <= avail { f32::INFINITY } else { (avail / shown.len().max(1) as f32 - 16.0).max(40.0) };
            for (i, (label, path)) in shown.iter().enumerate() {
                if i > 0 {
                    chevron(ui);
                }
                let last = i == shown.len() - 1;
                let color = if last { t.ink } else { t.ink_soft };
                let g = middle(ui.painter(), label, theme::body(12.0), budget, color);
                let (r, resp) = ui.allocate_exact_size(g.size(), Sense::click());
                ui.painter().galley(r.min, g, color);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    acts.push(Act::Go(side, path.clone()));
                }
            }
        });
    });
}

fn crumbs(pane: &Pane, title: &str) -> Vec<(String, String)> {
    if pane.side == Side::Phone {
        let comps = rpath::components(&pane.path);
        let mut out = vec![(title.to_string(), "/".to_string())];
        for i in 0..comps.len() {
            out.push((comps[i].clone(), format!("/{}", comps[..=i].join("/"))));
        }
        return out;
    }
    let path = PathBuf::from(&pane.path);
    let home = dirs::home_dir().filter(|h| path.starts_with(h));
    let (start, label) = match home {
        Some(h) => {
            let l = h.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Home".into());
            (h, l)
        }
        None => {
            let root = path.ancestors().last().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("/"));
            let l = root.to_string_lossy().trim_end_matches(['\\', '/']).to_string();
            (root, if l.is_empty() { "/".into() } else { l })
        }
    };
    let mut out = vec![(label, start.to_string_lossy().into_owned())];
    let mut acc = start.clone();
    if let Ok(rest) = path.strip_prefix(&start) {
        for c in rest.components() {
            acc.push(c);
            out.push((c.as_os_str().to_string_lossy().into_owned(), acc.to_string_lossy().into_owned()));
        }
    }
    out
}

fn places() -> Vec<(String, String)> {
    let mut out = vec![];
    let label = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string_lossy().into_owned());
    if let Some(h) = dirs::home_dir() {
        out.push((label(&h), h.to_string_lossy().into_owned()));
    }
    for d in [dirs::desktop_dir(), dirs::document_dir(), dirs::download_dir(), dirs::picture_dir(), dirs::video_dir(), dirs::audio_dir()]
        .into_iter()
        .flatten()
    {
        if d.is_dir() {
            out.push((label(&d), d.to_string_lossy().into_owned()));
        }
    }
    if cfg!(windows) {
        for l in b'C'..=b'Z' {
            let root = format!("{}:\\", l as char);
            if Path::new(&root).is_dir() {
                out.push((format!("Drive {}:", l as char), root));
            }
        }
    }
    out
}

// ---------- helpers ----------

fn middle(p: &Painter, s: &str, font: FontId, max_w: f32, color: Color32) -> Arc<Galley> {
    let g = p.layout_no_wrap(s.to_string(), font.clone(), color);
    if g.size().x <= max_w {
        return g;
    }
    let chars: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    let make = |k: usize| {
        let head: String = chars[..k.div_ceil(2)].iter().collect();
        let tail: String = chars[chars.len() - k / 2..].iter().collect();
        format!("{head}...{tail}")
    };
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if p.layout_no_wrap(make(mid), font.clone(), color).size().x <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    p.layout_no_wrap(make(lo), font, color)
}

fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let mut n = String::new();
                while let Some(c) = x.peek().copied().filter(char::is_ascii_digit) {
                    n.push(c);
                    x.next();
                }
                let mut m = String::new();
                while let Some(d) = y.peek().copied().filter(char::is_ascii_digit) {
                    m.push(d);
                    y.next();
                }
                let (n, m) = (n.trim_start_matches('0'), m.trim_start_matches('0'));
                let o = n.len().cmp(&m.len()).then_with(|| n.cmp(m));
                if o.is_ne() {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                let o = c.to_lowercase().cmp(d.to_lowercase());
                if o.is_ne() {
                    return o;
                }
                x.next();
                y.next();
            }
        }
    }
}

fn date_str(secs: i64) -> String {
    let local = secs + droid::utc_offset();
    let (y, m, d) = droid::civil_from_days(local.div_euclid(86_400));
    let sod = local.rem_euclid(86_400);
    let (h, min) = (sod / 3600, sod % 3600 / 60);
    let (h12, ampm) = match h {
        0 => (12, "AM"),
        1..=11 => (h, "AM"),
        12 => (12, "PM"),
        _ => (h - 12, "PM"),
    };
    format!("{m}/{d}/{y}, {h12}:{min:02} {ampm}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec!["file10", "File2", "file1", "a"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, vec!["a", "file1", "File2", "file10"]);
    }
}
