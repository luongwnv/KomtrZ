use parking_lot::{Mutex, MutexGuard};
use std::collections::HashSet;
use std::sync::{Arc, LazyLock};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Free,
    User,
    AppData,
    Developer,
    Caches,
    Apps,
    System,
    Trash,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hint {
    None,
    Safe,
    Partial,
    Review,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub id: String,
    pub name: String,
    pub path: Option<String>,
    pub size: u64,
    pub kind: Kind,
    pub hint: Hint,
    pub children: Vec<Node>,
    pub loaded: bool,
    pub category: String,
    pub is_dir: bool,
}

impl Node {
    fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        path: Option<String>,
        size: u64,
        kind: Kind,
        hint: Hint,
        category: &str,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            path,
            size,
            kind,
            hint,
            children: vec![],
            loaded: true,
            category: category.to_string(),
            is_dir: true,
        }
    }

    pub fn can_drill(&self) -> bool {
        (self.loaded && self.children.len() > 1) || (!self.loaded && self.is_dir && self.path.is_some())
    }

    fn info(&self, idx: Option<Vec<usize>>) -> Item {
        Item {
            id: self.id.clone(),
            name: self.name.clone(),
            path: self.path.clone(),
            size: self.size,
            kind: self.kind,
            hint: self.hint,
            category: self.category.clone(),
            drill: self.can_drill(),
            idx,
        }
    }

    fn at(&self, idx: &[usize]) -> Option<&Node> {
        idx.iter().try_fold(self, |n, &i| n.children.get(i))
    }

    fn at_mut(&mut self, idx: &[usize]) -> Option<&mut Node> {
        idx.iter().try_fold(self, |n, &i| n.children.get_mut(i))
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub path: Option<String>,
    pub size: u64,
    pub kind: Kind,
    pub hint: Hint,
    pub category: String,
    pub drill: bool,
    pub idx: Option<Vec<usize>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CleanKind {
    Caches,
    Developer,
    PackageCaches,
    Logs,
    Temporary,
    Installers,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    AgentSessions,
    Trash,
}

impl CleanKind {
    pub fn safe(self) -> bool {
        !matches!(self, Self::Installers | Self::AgentSessions | Self::Trash)
    }
}

#[derive(Clone, Debug)]
pub struct CleanItem {
    pub id: String,
    pub kind: CleanKind,
    pub name: String,
    pub targets: Vec<String>,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub contents_only: bool,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub older_than_days: Option<u64>,
    pub size: u64,
    pub blocked_by: Option<String>,
    pub denied: bool,
}

impl CleanItem {
    fn new(kind: CleanKind, name: &str, targets: Vec<String>, contents_only: bool, older_than_days: Option<u64>) -> Self {
        let id = format!("{kind:?}:{}", targets.first().cloned().unwrap_or_default());
        Self { id, kind, name: name.to_string(), targets, contents_only, older_than_days, size: 0, blocked_by: None, denied: false }
    }

    pub fn safe(&self) -> bool {
        self.kind.safe() && self.blocked_by.is_none() && !self.denied
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Target {
    Volume {
        mount: String,
        title: String,
        total: u64,
        free: u64,
        system: bool,
    },
    #[cfg_attr(not(windows), allow(dead_code))]
    Folder(String),
}

impl Target {
    pub fn title(&self) -> String {
        match self {
            Self::Volume { title, .. } => title.clone(),
            Self::Folder(p) => file_name(p),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LayoutKey {
    pub version: u64,
    pub w: i32,
    pub h: i32,
}

#[derive(Default)]
pub struct Layout {
    pub key: Option<LayoutKey>,
    pub pending: bool,
    pub cells: Arc<Vec<MapCell>>,
}

#[derive(Default)]
pub struct Store {
    pub root: Option<Node>,
    pub trail: Vec<Vec<usize>>,
    pub target: Option<Target>,
    pub scanning: bool,
    pub progress: f32,
    pub progress_text: String,
    pub scanned_at: Option<Instant>,
    pub version: u64,
    pub volume_free: u64,
    pub mock: bool,
    pub clean_items: Vec<CleanItem>,
    pub selected: HashSet<String>,
    pub clean_busy: bool,
    pub clean_scanned: Option<Instant>,
    pub toast: Option<(String, bool)>,
    pub layout: Layout,
    pub menu: Option<Item>,
    pub confirm_clean: bool,
    pub trash_target: Option<Item>,
}

static STORE: LazyLock<Mutex<Store>> = LazyLock::new(|| Mutex::new(Store::default()));

pub fn store() -> MutexGuard<'static, Store> {
    STORE.lock()
}

impl Store {
    pub fn current(&self) -> Option<&Node> {
        let root = self.root.as_ref()?;
        match self.trail.last() {
            Some(idx) => root.at(idx),
            None => Some(root),
        }
    }

    pub fn trail_names(&self) -> Vec<String> {
        let Some(root) = &self.root else { return vec![] };
        self.trail.iter().map(|i| root.at(i).map(|n| n.name.clone()).unwrap_or_default()).collect()
    }

    pub fn safe_items(&self) -> Vec<CleanItem> {
        let mut v: Vec<CleanItem> = self.clean_items.iter().filter(|i| i.safe()).cloned().collect();
        v.sort_by_key(|n| std::cmp::Reverse(n.size));
        v
    }

    pub fn selected_safe(&self) -> u64 {
        self.clean_items.iter().filter(|i| i.safe() && self.selected.contains(&i.id)).map(|i| i.size).sum()
    }

    pub fn total_found(&self) -> u64 {
        self.clean_items.iter().map(|i| i.size).sum()
    }

    pub fn go_up(&mut self, index: Option<usize>) {
        match index {
            Some(i) => self.trail.truncate(i + 1),
            None => self.trail.clear(),
        }
        self.version += 1;
    }
}

pub fn home() -> String {
    backend(store().mock).home()
}

pub fn reveal(path: &str) {
    backend(store().mock).reveal(path);
}

pub fn scan(ctx: &egui::Context, target: Target, mock: bool) {
    {
        let mut st = store();
        if st.scanning {
            return;
        }
        st.scanning = true;
        st.mock = mock;
        st.progress = 0.0;
        st.progress_text = "Reading what takes the space".into();
        st.target = Some(target.clone());
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let progress = |p: f32, text: String| {
            let mut st = store();
            st.progress = p;
            st.progress_text = text;
            drop(st);
            ctx.request_repaint();
        };
        let tree = backend(mock).build(&target, &progress);
        let mut st = store();
        st.volume_free = match &target {
            Target::Volume { free, .. } => *free,
            Target::Folder(_) => 0,
        };
        st.root = Some(tree);
        st.trail.clear();
        st.scanning = false;
        st.scanned_at = Some(Instant::now());
        st.version += 1;
        drop(st);
        ctx.request_repaint();
    });
}

pub fn rescan(ctx: &egui::Context) {
    let (target, mock) = {
        let st = store();
        (st.target.clone(), st.mock)
    };
    if let Some(t) = target {
        scan(ctx, t, mock);
    }
}

pub fn drill(ctx: &egui::Context, item: &Item) {
    let Some(idx) = item.idx.clone() else { return };
    let mut st = store();
    let mock = st.mock;
    let Some(node) = st.root.as_ref().and_then(|r| r.at(&idx)).cloned() else { return };
    if !node.can_drill() || node.id != item.id {
        return;
    }
    if node.loaded {
        st.trail.push(idx);
        st.version += 1;
        return;
    }
    if st.scanning {
        return;
    }
    st.scanning = true;
    st.progress_text = format!("Measuring {}", node.name);
    drop(st);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let mut kids = backend(mock).children(&node);
        kids.sort_by_key(|n| std::cmp::Reverse(n.size));
        let mut st = store();
        st.scanning = false;
        if let Some(n) = st.root.as_mut().and_then(|r| r.at_mut(&idx)).filter(|n| n.id == node.id) {
            n.children = kids;
            n.loaded = true;
            if n.children.len() > 1 {
                st.trail.push(idx);
            }
        }
        st.version += 1;
        drop(st);
        ctx.request_repaint();
    });
}

pub fn clean_scan(ctx: &egui::Context) {
    let mock = {
        let mut st = store();
        if st.clean_busy {
            return;
        }
        st.clean_busy = true;
        st.mock
    };
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let items: Vec<CleanItem> = backend(mock).clean_candidates().into_iter().filter(|i| i.size > 0).collect();
        let mut st = store();
        st.selected = items.iter().filter(|i| i.safe()).map(|i| i.id.clone()).collect();
        st.clean_items = items;
        st.clean_busy = false;
        st.clean_scanned = Some(Instant::now());
        drop(st);
        ctx.request_repaint();
    });
}

pub fn clean_selected(ctx: &egui::Context) {
    let (targets, mock) = {
        let mut st = store();
        if st.clean_busy {
            return;
        }
        let t: Vec<CleanItem> = st.clean_items.iter().filter(|i| i.safe() && st.selected.contains(&i.id)).cloned().collect();
        if t.is_empty() {
            return;
        }
        st.clean_busy = true;
        (t, st.mock)
    };
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let (freed, failures) = backend(mock).clean(&targets);
        {
            let mut st = store();
            st.clean_busy = false;
            st.toast = Some(if failures > 0 {
                (format!("Freed {}; {failures} files couldn't be removed", crate::fmt::bytes(freed as f64)), true)
            } else {
                (format!("Freed {}", crate::fmt::bytes(freed as f64)), false)
            });
        }
        ctx.request_repaint();
        clean_scan(&ctx);
    });
}

pub fn recycle(ctx: &egui::Context, path: String) {
    let mock = store().mock;
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let ok = backend(mock).recycle(&path).is_ok();
        let bin = if cfg!(target_os = "macos") { "Trash" } else { "Recycle Bin" };
        store().toast = Some(if ok { (format!("Moved to the {bin}"), false) } else { (format!("Couldn't move it to the {bin}"), true) });
        ctx.request_repaint();
        if ok {
            rescan(&ctx);
        }
    });
}

#[cfg(windows)]
pub fn pick_folder(ctx: &egui::Context) {
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        if let Some(p) = win::pick_folder() {
            scan(&ctx, Target::Folder(p), false);
        }
    });
}

pub fn request_layout(ctx: &egui::Context, w: f32, h: f32) {
    let mut st = store();
    let key = LayoutKey { version: st.version, w: (w / 8.0) as i32, h: (h / 8.0) as i32 };
    if st.layout.key == Some(key) || st.layout.pending || w <= 50.0 {
        return;
    }
    let Some(node) = st.current() else { return };
    let base: Vec<usize> = st.trail.last().cloned().unwrap_or_default();
    let snap: Vec<(Item, Vec<Item>)> = node
        .children
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut ci = base.clone();
            ci.push(i);
            let kids = c
                .children
                .iter()
                .enumerate()
                .map(|(k, g)| {
                    let mut gi = ci.clone();
                    gi.push(k);
                    g.info(Some(gi))
                })
                .collect();
            (c.info(Some(ci)), kids)
        })
        .collect();
    let parent = node.info(None);
    let nested = st.trail.is_empty();
    st.layout.pending = true;
    drop(st);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let cells = compute(&parent, &snap, w as f64, h as f64, nested);
        let mut st = store();
        st.layout.cells = Arc::new(cells);
        st.layout.key = Some(key);
        st.layout.pending = false;
        drop(st);
        ctx.request_repaint();
    });
}

fn file_name(p: &str) -> String {
    let t = p.trim_end_matches(['\\', '/']);
    t.rsplit(['\\', '/']).next().filter(|s| !s.is_empty()).unwrap_or(t).to_string()
}

fn join(base: &str, name: &str) -> String {
    if base.ends_with('\\') || base.ends_with('/') {
        format!("{base}{name}")
    } else if base.starts_with('/') && !base.contains('\\') {
        format!("{base}/{name}")
    } else {
        format!("{base}\\{name}")
    }
}

// ---------- map layout ----------

#[derive(Clone, Debug)]
pub struct MapCell {
    pub item: Item,
    pub poly: Vec<P>,
    pub outline: Vec<P>,
    pub contours: Vec<Vec<P>>,
    pub category_name: String,
    pub area: f64,
    pub centroid: Option<P>,
    pub bounds: (P, P),
}

fn display(children: &[Item], parent: &Item, max_count: usize, min_share: f64) -> Vec<Item> {
    let total = (children.iter().map(|c| c.size as f64).sum::<f64>()).max(1.0);
    let mut sorted: Vec<&Item> = children.iter().collect();
    sorted.sort_by_key(|n| std::cmp::Reverse(n.size));
    let mut shown: Vec<Item> = vec![];
    let mut rest_items: Vec<&Item> = vec![];
    for c in sorted {
        if shown.len() < max_count && c.size as f64 / total >= min_share {
            shown.push(c.clone());
        } else {
            rest_items.push(c);
        }
    }
    let rest: u64 = rest_items.iter().map(|c| c.size).sum();
    if rest > 0 {
        if rest_items.len() == 1 {
            shown.push(rest_items[0].clone());
        } else {
            shown.push(Item {
                id: format!("{}:rest", parent.id),
                name: format!("{} more", rest_items.len()),
                path: None,
                size: rest,
                kind: parent.kind,
                hint: parent.hint,
                category: parent.category.clone(),
                drill: false,
                idx: None,
            });
        }
    }
    shown
}

fn usable(shape: &[P]) -> bool {
    let a = geo::area(shape);
    let (lo, hi) = geo::bounds(shape);
    let (w, h) = (hi.x - lo.x, hi.y - lo.y);
    let longest = w.max(h);
    a > 260.0 && w.min(h) > 12.0 && a / (longest * longest).max(1.0) > 0.12
}

fn make_cell(item: Item, poly: Vec<P>, shape: Vec<P>, category_name: String) -> MapCell {
    let contours = if item.kind == Kind::Free {
        let mut out = vec![];
        let mut p = Some(shape.clone());
        let mut step = 0;
        while let Some(cur) = p {
            if geo::area(&cur) <= 300.0 || step >= 40 {
                break;
            }
            out.push(geo::rounded(&cur, 22.0));
            p = geo::inset(&cur, 7.0);
            step += 1;
        }
        out
    } else {
        vec![]
    };
    MapCell {
        outline: geo::rounded(&shape, 22.0),
        area: geo::area(&shape),
        centroid: geo::centroid(&shape),
        bounds: geo::bounds(&shape),
        contours,
        item,
        poly,
        category_name,
    }
}

pub fn compute(parent: &Item, children: &[(Item, Vec<Item>)], w: f64, h: f64, nested: bool) -> Vec<MapCell> {
    if w <= 40.0 || h <= 40.0 {
        return vec![];
    }
    let rect = vec![P::new(0.0, 0.0), P::new(w, 0.0), P::new(w, h), P::new(0.0, h)];
    let items: Vec<Item> = children.iter().map(|c| c.0.clone()).collect();
    let top = display(&items, parent, if nested { 18 } else { 30 }, if nested { 0.003 } else { 0.006 });
    let polys = voronoi::layout(&top.iter().map(|c| c.size.max(1) as f64).collect::<Vec<_>>(), &rect, 160, 7);
    let mut cells = vec![];
    for (i, child) in top.into_iter().enumerate() {
        let Some(poly) = polys.get(i).cloned() else { break };
        let grand: &[Item] = children.iter().find(|c| c.0.id == child.id).map(|c| c.1.as_slice()).unwrap_or(&[]);
        let can_nest = nested && child.kind != Kind::Free && grand.len() > 1 && geo::area(&poly) > 9000.0;
        let region = if can_nest { geo::inset(&poly, 3.0) } else { None };
        if let Some(region) = region {
            let kids = display(grand, &child, 8, 0.06);
            let sub = voronoi::layout(&kids.iter().map(|c| c.size.max(1) as f64).collect::<Vec<_>>(), &region, 120, i + 3);
            for (k, kid) in kids.into_iter().enumerate() {
                let Some(sp) = sub.get(k) else { break };
                if let Some(shape) = geo::inset(sp, 3.0).filter(|s| usable(s)) {
                    cells.push(make_cell(kid, sp.clone(), shape, child.name.clone()));
                }
            }
        } else if let Some(shape) = geo::inset(&poly, 4.0).filter(|s| usable(s)) {
            let cat = child.category.clone();
            cells.push(make_cell(child, poly, shape, cat));
        }
    }
    cells
}

// ---------- geometry ----------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct P {
    pub x: f64,
    pub y: f64,
}

impl P {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

fn hypot(x: f64, y: f64) -> f64 {
    x.hypot(y)
}

pub mod geo {
    use super::{P, hypot};

    pub fn area(p: &[P]) -> f64 {
        signed_area(p).abs()
    }

    pub fn signed_area(p: &[P]) -> f64 {
        if p.len() < 3 {
            return 0.0;
        }
        let mut a = 0.0;
        for i in 0..p.len() {
            let j = (i + 1) % p.len();
            a += p[i].x * p[j].y - p[j].x * p[i].y;
        }
        a / 2.0
    }

    pub fn centroid(p: &[P]) -> Option<P> {
        if p.len() < 3 {
            return None;
        }
        let (mut cx, mut cy, mut a) = (0.0, 0.0, 0.0);
        for i in 0..p.len() {
            let j = (i + 1) % p.len();
            let cross = p[i].x * p[j].y - p[j].x * p[i].y;
            a += cross;
            cx += (p[i].x + p[j].x) * cross;
            cy += (p[i].y + p[j].y) * cross;
        }
        if a.abs() <= 1e-9 {
            return None;
        }
        Some(P::new(cx / (3.0 * a), cy / (3.0 * a)))
    }

    pub fn clip(poly: &[P], a: P, b: f64) -> Vec<P> {
        if poly.is_empty() {
            return vec![];
        }
        let val = |p: P| a.x * p.x + a.y * p.y - b;
        let mut out = Vec::with_capacity(poly.len() + 1);
        for i in 0..poly.len() {
            let cur = poly[i];
            let nxt = poly[(i + 1) % poly.len()];
            let (vc, vn) = (val(cur), val(nxt));
            if vc <= 0.0 {
                out.push(cur);
            }
            if (vc <= 0.0) != (vn <= 0.0) {
                let t = vc / (vc - vn);
                out.push(P::new(cur.x + (nxt.x - cur.x) * t, cur.y + (nxt.y - cur.y) * t));
            }
        }
        out
    }

    pub fn simplify(poly: &[P]) -> Vec<P> {
        let mut pts: Vec<P> = vec![];
        for &p in poly {
            if pts.last().is_none_or(|l| hypot(l.x - p.x, l.y - p.y) > 1.5) {
                pts.push(p);
            }
        }
        if pts.len() > 2 {
            let (f, l) = (pts[0], pts[pts.len() - 1]);
            if hypot(f.x - l.x, f.y - l.y) <= 1.5 {
                pts.pop();
            }
        }
        let mut changed = true;
        while changed && pts.len() > 3 {
            changed = false;
            let n = pts.len();
            for i in 0..n {
                let (a, b, c) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
                let cross = (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x);
                if cross.abs() < 0.5 * hypot(c.x - a.x, c.y - a.y).max(1.0) {
                    pts.remove(i);
                    changed = true;
                    break;
                }
            }
        }
        pts
    }

    pub fn shrink(poly: &[P], d: f64) -> Option<Vec<P>> {
        let c = centroid(poly)?;
        let (lo, hi) = bounds(poly);
        let k = (1.0 - 2.0 * d / (hi.x - lo.x).min(hi.y - lo.y).max(1.0)).max(0.0);
        if k <= 0.05 {
            return None;
        }
        Some(poly.iter().map(|p| P::new(c.x + (p.x - c.x) * k, c.y + (p.y - c.y) * k)).collect())
    }

    pub fn inset(raw: &[P], d: f64) -> Option<Vec<P>> {
        let poly = simplify(raw);
        if poly.len() <= 2 || area(&poly) <= d * d * 6.0 {
            return None;
        }
        if let Some(r) = offset_inset(&poly, d)
            && r.iter().all(|p| contains(&poly, *p))
        {
            return Some(r);
        }
        shrink(&poly, d)
    }

    fn offset_inset(poly: &[P], d: f64) -> Option<Vec<P>> {
        let n = poly.len();
        let ccw = signed_area(poly) > 0.0;
        let mut lines = Vec::with_capacity(n);
        for i in 0..n {
            let (p1, p2) = (poly[i], poly[(i + 1) % n]);
            let (dx, dy) = (p2.x - p1.x, p2.y - p1.y);
            let len = hypot(dx, dy).max(1e-6);
            let (mut nx, mut ny) = (-dy / len, dx / len);
            if !ccw {
                nx = -nx;
                ny = -ny;
            }
            lines.push((P::new(p1.x + nx * d, p1.y + ny * d), P::new(p2.x + nx * d, p2.y + ny * d)));
        }
        let mut result = vec![];
        for i in 0..n {
            let (l1, l2) = (lines[(i + n - 1) % n], lines[i]);
            if let Some(x) = intersect(l1.0, l1.1, l2.0, l2.1) {
                result.push(x);
            }
        }
        if result.len() > 2 && signed_area(&result) * signed_area(poly) > 0.0 && area(&result) > 4.0 { Some(result) } else { None }
    }

    fn intersect(a1: P, a2: P, b1: P, b2: P) -> Option<P> {
        let d = (a1.x - a2.x) * (b1.y - b2.y) - (a1.y - a2.y) * (b1.x - b2.x);
        if d.abs() <= 1e-9 {
            return None;
        }
        let t = ((a1.x - b1.x) * (b1.y - b2.y) - (a1.y - b1.y) * (b1.x - b2.x)) / d;
        Some(P::new(a1.x + t * (a2.x - a1.x), a1.y + t * (a2.y - a1.y)))
    }

    pub fn blunt(poly: &[P]) -> Vec<P> {
        let n = poly.len();
        if n <= 2 {
            return poly.to_vec();
        }
        let mut out = vec![];
        for i in 0..n {
            let (prev, cur, next) = (poly[(i + n - 1) % n], poly[i], poly[(i + 1) % n]);
            let v1 = P::new(prev.x - cur.x, prev.y - cur.y);
            let v2 = P::new(next.x - cur.x, next.y - cur.y);
            let (l1, l2) = (hypot(v1.x, v1.y), hypot(v2.x, v2.y));
            if l1 <= 0.5 || l2 <= 0.5 {
                out.push(cur);
                continue;
            }
            let cos_a = (v1.x * v2.x + v1.y * v2.y) / (l1 * l2);
            if cos_a > 0.35 {
                let cut = l1.min(l2) * 0.38;
                out.push(P::new(cur.x + v1.x / l1 * cut, cur.y + v1.y / l1 * cut));
                out.push(P::new(cur.x + v2.x / l2 * cut, cur.y + v2.y / l2 * cut));
            } else {
                out.push(cur);
            }
        }
        out
    }

    pub fn rounded(raw: &[P], radius: f64) -> Vec<P> {
        let poly = blunt(raw);
        let n = poly.len();
        if n <= 2 {
            return poly;
        }
        let mut out = vec![];
        for i in 0..n {
            let (prev, cur, next) = (poly[(i + n - 1) % n], poly[i], poly[(i + 1) % n]);
            let (lp, ln) = (hypot(cur.x - prev.x, cur.y - prev.y), hypot(next.x - cur.x, next.y - cur.y));
            let r = radius.min(lp * 0.45).min(ln * 0.45).max(0.0);
            if r < 0.01 || lp < 1e-6 || ln < 1e-6 {
                out.push(cur);
                continue;
            }
            let u1 = P::new((prev.x - cur.x) / lp, (prev.y - cur.y) / lp);
            let u2 = P::new((next.x - cur.x) / ln, (next.y - cur.y) / ln);
            let theta = (u1.x * u2.x + u1.y * u2.y).clamp(-1.0, 1.0).acos();
            if theta < 1e-3 || std::f64::consts::PI - theta < 1e-3 {
                out.push(cur);
                continue;
            }
            let half = theta / 2.0;
            let d = (r / half.tan()).min(lp * 0.5).min(ln * 0.5);
            let r = d * half.tan();
            let t1 = P::new(cur.x + u1.x * d, cur.y + u1.y * d);
            let t2 = P::new(cur.x + u2.x * d, cur.y + u2.y * d);
            let bl = hypot(u1.x + u2.x, u1.y + u2.y).max(1e-9);
            let dist = r / half.sin();
            let c = P::new(cur.x + (u1.x + u2.x) / bl * dist, cur.y + (u1.y + u2.y) / bl * dist);
            let a1 = (t1.y - c.y).atan2(t1.x - c.x);
            let a2 = (t2.y - c.y).atan2(t2.x - c.x);
            let mut delta = a2 - a1;
            while delta > std::f64::consts::PI {
                delta -= std::f64::consts::TAU;
            }
            while delta < -std::f64::consts::PI {
                delta += std::f64::consts::TAU;
            }
            let steps = ((delta.abs() * r / 2.5).ceil() as usize).clamp(2, 14);
            for s in 0..=steps {
                let a = a1 + delta * s as f64 / steps as f64;
                out.push(P::new(c.x + r * a.cos(), c.y + r * a.sin()));
            }
        }
        out
    }

    pub fn contains(poly: &[P], p: P) -> bool {
        let mut inside = false;
        if poly.is_empty() {
            return false;
        }
        let mut j = poly.len() - 1;
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[j]);
            if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
                inside = !inside;
            }
            j = i;
        }
        inside
    }

    pub fn bounds(poly: &[P]) -> (P, P) {
        let Some(f) = poly.first() else { return (P::new(0.0, 0.0), P::new(0.0, 0.0)) };
        let (mut lo, mut hi) = (*f, *f);
        for p in poly {
            lo.x = lo.x.min(p.x);
            lo.y = lo.y.min(p.y);
            hi.x = hi.x.max(p.x);
            hi.y = hi.y.max(p.y);
        }
        (lo, hi)
    }
}

pub mod voronoi {
    use super::{P, geo, hypot};

    pub fn layout(weights: &[f64], region: &[P], iterations: usize, seed: usize) -> Vec<Vec<P>> {
        let n = weights.len();
        if n == 0 {
            return vec![];
        }
        if n == 1 {
            return vec![region.to_vec()];
        }
        let total = weights.iter().sum::<f64>().max(1e-9);
        let region_area = geo::area(region);
        let targets: Vec<f64> = weights.iter().map(|w| w / total * region_area).collect();
        let (lo, hi) = geo::bounds(region);
        let (bw, bh) = (hi.x - lo.x, hi.y - lo.y);
        let center = geo::centroid(region).unwrap_or(P::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0));

        let golden = std::f64::consts::PI * (3.0 - 5f64.sqrt());
        let mut rng = (seed as i64).wrapping_mul(2654435761).wrapping_add(n as i64) as u64;
        let mut rand = || {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((rng >> 33) % 10000) as f64 / 10000.0
        };
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by(|&a, &b| weights[b].total_cmp(&weights[a]));
        let mut sites = vec![center; n];
        for (rank, &idx) in order.iter().enumerate() {
            let r = (rank as f64 + 0.5).sqrt() / (n as f64).sqrt() * 0.42;
            let a = rank as f64 * golden + rand() * 0.3;
            let mut p = P::new(center.x + a.cos() * r * bw, center.y + a.sin() * r * bh);
            let mut tries = 0;
            while !geo::contains(region, p) && tries < 12 {
                p = P::new((p.x + center.x) / 2.0, (p.y + center.y) / 2.0);
                tries += 1;
            }
            sites[idx] = p;
        }
        let mut w = vec![region_area / n as f64 * 0.02; n];

        for iter in 0..iterations {
            let cells = power(&sites, &w, region);
            let mut max_err: f64 = 0.0;
            for i in 0..n {
                if let Some(c) = geo::centroid(&cells[i])
                    && geo::contains(region, c)
                {
                    sites[i] = c;
                }
            }
            for i in 0..n {
                let a = geo::area(&cells[i]).max(1.0);
                let f = targets[i] / a;
                max_err = max_err.max((1.0 - f).abs());
                w[i] = (w[i] * f.powf(0.9)).max(1.0);
            }
            for i in 0..n {
                let mut nearest = f64::MAX;
                for j in 0..n {
                    if j != i {
                        nearest = nearest.min(hypot(sites[i].x - sites[j].x, sites[i].y - sites[j].y));
                    }
                }
                let cap = nearest * nearest * 0.95;
                if w[i] > cap {
                    w[i] = cap;
                }
            }
            if iter > 30 && max_err < 0.015 {
                break;
            }
        }
        power(&sites, &w, region)
    }

    pub fn power(sites: &[P], weights: &[f64], region: &[P]) -> Vec<Vec<P>> {
        let n = sites.len();
        let mut result = vec![vec![]; n];
        for i in 0..n {
            let mut poly = region.to_vec();
            let pi = sites[i];
            for j in 0..n {
                if j == i {
                    continue;
                }
                let pj = sites[j];
                let a = P::new(2.0 * (pj.x - pi.x), 2.0 * (pj.y - pi.y));
                let b = (pj.x * pj.x + pj.y * pj.y) - (pi.x * pi.x + pi.y * pi.y) - weights[j] + weights[i];
                poly = geo::clip(&poly, a, b);
                if poly.len() < 3 {
                    break;
                }
            }
            result[i] = poly;
        }
        result
    }
}

// ---------- platform backends ----------

trait Backend: Sync {
    fn build(&self, target: &Target, progress: &(dyn Fn(f32, String) + Sync)) -> Node;
    fn children(&self, node: &Node) -> Vec<Node>;
    fn clean_candidates(&self) -> Vec<CleanItem>;
    fn clean(&self, items: &[CleanItem]) -> (u64, usize);
    fn reveal(&self, path: &str);
    fn recycle(&self, path: &str) -> Result<(), String>;
    fn home(&self) -> String;
}

fn backend(mock: bool) -> &'static dyn Backend {
    #[cfg(windows)]
    if !mock {
        return &win::Win;
    }
    #[cfg(target_os = "macos")]
    if !mock {
        return &mac::Mac;
    }
    let _ = mock;
    &mock::Mock
}

#[allow(clippy::too_many_arguments)]
fn source_node(
    path: &str,
    name: String,
    bytes: u64,
    is_dir: bool,
    kids: Vec<(String, u64, bool)>,
    kind: Kind,
    hint: Hint,
    category: &str,
) -> Node {
    let mut node = Node::new(path, name, Some(path.to_string()), bytes, kind, hint, category);
    node.is_dir = is_dir;
    node.loaded = !is_dir;
    if is_dir && !kids.is_empty() {
        let mut children: Vec<Node> = kids
            .into_iter()
            .filter(|k| k.1 > 0)
            .map(|(cname, csize, cdir)| {
                let cp = join(path, &cname);
                let mut c = Node::new(cp.clone(), cname, Some(cp), csize, kind, hint, category);
                c.loaded = false;
                c.is_dir = cdir;
                c
            })
            .collect();
        children.sort_by_key(|n| std::cmp::Reverse(n.size));
        node.loaded = true;
        node.children = children;
        if node.children.len() <= 1 {
            node.children.clear();
            node.loaded = !is_dir;
        }
    }
    node
}

fn finish_tree(
    root_name: String,
    total: u64,
    free: u64,
    mut categories: Vec<Node>,
    mut system_kids: Vec<Node>,
    rest_name: &str,
    categorized: bool,
) -> Node {
    let measured: u64 = categories.iter().map(|c| c.size).sum::<u64>() + system_kids.iter().map(|c| c.size).sum::<u64>();
    let used = total.saturating_sub(free);
    let remainder = used.saturating_sub(measured);
    if remainder > 0 {
        let mut n = Node::new("sys:rest", rest_name, None, remainder, Kind::System, Hint::None, "System and others");
        n.is_dir = false;
        system_kids.push(n);
    }
    system_kids.retain(|n| n.size > 0);
    system_kids.sort_by_key(|n| std::cmp::Reverse(n.size));
    let system_size: u64 = system_kids.iter().map(|c| c.size).sum();
    if system_size > 0 {
        if categorized {
            let mut cat = Node::new("cat:system", "System and others", None, system_size, Kind::System, Hint::None, "System and others");
            cat.children = system_kids;
            categories.push(cat);
        } else {
            categories.extend(system_kids);
        }
    }
    if total > 0 {
        let mut f = Node::new("free", "Free", None, free, Kind::Free, Hint::None, "Free");
        f.is_dir = false;
        categories.push(f);
    }
    categories.sort_by_key(|n| std::cmp::Reverse(n.size));
    let mut root = Node::new(if categorized { "root" } else { "root:generic" }, root_name, None, total, Kind::System, Hint::None, "");
    if total == 0 {
        root.size = categories.iter().map(|c| c.size).sum();
    }
    root.children = categories;
    root
}

fn generic_kind(name: &str) -> (Kind, Hint) {
    let l = name.to_lowercase();
    if l == "$recycle.bin" {
        (Kind::Trash, Hint::Review)
    } else if ["steamlibrary", "xboxgames", "epic games", "games", "program files", "program files (x86)", "riot games"]
        .contains(&l.as_str())
    {
        (Kind::Apps, Hint::None)
    } else if l == "windows" || l == "programdata" || l.ends_with(".sys") {
        (Kind::System, Hint::None)
    } else if l.starts_with('.') || l == "appdata" || l == "temp" || l == "tmp" {
        (Kind::AppData, Hint::None)
    } else {
        (Kind::User, Hint::None)
    }
}

// ---------- mock backend ----------

mod mock {
    use super::*;
    use std::time::Duration;

    pub struct Mock;

    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const HOME: &str = r"C:\Users\alex";

    static REMOVED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

    fn g(v: f64) -> u64 {
        (v * GIB) as u64
    }

    fn hash(s: &str) -> u64 {
        s.bytes().fold(1469598103934665603u64, |h, b| (h ^ b as u64).wrapping_mul(1099511628211))
    }

    type Src = (&'static str, &'static str, f64, &'static [(&'static str, f64)]);

    fn category(name: &str, kind: Kind, hint: Hint, list: &[Src]) -> Option<Node> {
        let removed = REMOVED.lock();
        let kids: Vec<Node> = list
            .iter()
            .filter(|(_, p, _, _)| !removed.contains(&p.replace("~", HOME)))
            .map(|(n, p, size, sub)| {
                let path = p.replace("~", HOME);
                let h = if path.ends_with(r"\Downloads") {
                    Hint::Review
                } else if name == "Documents and downloads" {
                    Hint::None
                } else {
                    hint
                };
                let kids = sub.iter().map(|(c, s)| (c.to_string(), g(*s), !c.contains('.') || c.starts_with('.'))).collect();
                let is_dir = !n.ends_with(".sys");
                source_node(&path, n.to_string(), g(*size), is_dir, kids, kind, h, name)
            })
            .collect();
        if kids.is_empty() {
            return None;
        }
        let mut cat = Node::new(format!("cat:{name}"), name, None, kids.iter().map(|k| k.size).sum(), kind, hint, name);
        cat.children = kids;
        cat.children.sort_by_key(|n| std::cmp::Reverse(n.size));
        Some(cat)
    }

    fn system_tree(total: u64, free: u64, progress: &(dyn Fn(f32, String) + Sync)) -> Node {
        let steps = 214;
        for i in 1..=12 {
            std::thread::sleep(Duration::from_millis(70));
            let d = steps * i / 12;
            progress(d as f32 / steps as f32, format!("Measured {d} of {steps} places"));
        }
        let sources: Vec<(&str, Kind, Hint, &[Src])> = vec![
            (
                "Projects and code",
                Kind::User,
                Hint::None,
                &[
                    (
                        "source",
                        r"~\source",
                        24.6,
                        &[
                            ("repos", 17.9),
                            ("komtr-windows", 3.1),
                            ("unreal-sandbox", 2.2),
                            ("dotfiles", 0.4),
                            ("scratch", 0.6),
                            ("playground", 0.4),
                        ],
                    ),
                    ("Unity Projects", r"~\Unity Projects", 9.8, &[("Roguelite", 6.1), ("ShaderLab", 2.4), ("Prototype", 1.3)]),
                    ("dev", r"~\dev", 4.1, &[("go", 1.8), ("python", 1.2), ("rust", 0.8), ("notes", 0.3)]),
                    ("Zotero", r"~\Zotero", 1.6, &[("storage", 1.4), ("zotero.sqlite", 0.2)]),
                    ("Calibre Library", r"~\Calibre Library", 0.9, &[]),
                ],
            ),
            (
                "Documents and downloads",
                Kind::User,
                Hint::Review,
                &[
                    (
                        "Downloads",
                        r"~\Downloads",
                        34.8,
                        &[
                            ("Win11_24H2_English_x64.iso", 5.8),
                            ("ubuntu-24.04-desktop-amd64.iso", 5.9),
                            ("DaVinci_Resolve_19.zip", 4.4),
                            ("VisualStudioSetup.exe", 0.004),
                            ("Videos", 6.3),
                            ("datasets", 7.1),
                            ("Photos 2023.zip", 3.6),
                            ("drivers", 1.7),
                        ],
                    ),
                    (
                        "Documents",
                        r"~\Documents",
                        21.4,
                        &[
                            ("Virtual Machines", 11.2),
                            ("My Games", 2.6),
                            ("Adobe", 1.9),
                            ("Taxes", 0.9),
                            ("Work", 3.4),
                            ("Zoom", 0.8),
                            ("WindowsPowerShell", 0.1),
                        ],
                    ),
                    (
                        "Desktop",
                        r"~\Desktop",
                        6.9,
                        &[("Screen recordings", 4.2), ("Invoices", 0.6), ("render-final.mp4", 1.8), ("notes.txt", 0.001)],
                    ),
                ],
            ),
            (
                "Photos and media",
                Kind::User,
                Hint::None,
                &[
                    (
                        "Pictures",
                        r"~\Pictures",
                        22.6,
                        &[("Camera Roll", 9.4), ("Lightroom", 7.8), ("Screenshots", 2.1), ("Wallpapers", 1.1), ("Scans", 2.2)],
                    ),
                    ("Videos", r"~\Videos", 13.1, &[("Captures", 8.2), ("Edits", 3.9), ("Clips", 1.0)]),
                    ("Music", r"~\Music", 2.4, &[("iTunes", 1.6), ("Samples", 0.8)]),
                ],
            ),
            (
                "OneDrive files",
                Kind::User,
                Hint::None,
                &[
                    ("OneDrive", r"~\OneDrive", 6.2, &[("Documents", 2.8), ("Pictures", 2.4), ("Desktop", 1.0)]),
                    ("OneDrive - Contoso", r"~\OneDrive - Contoso", 3.5, &[("Shared", 2.1), ("Projects", 1.4)]),
                ],
            ),
            (
                "Chats",
                Kind::User,
                Hint::None,
                &[
                    ("Telegram Desktop", r"~\AppData\Roaming\Telegram Desktop", 3.4, &[("tdata", 3.4)]),
                    (
                        "WhatsAppDesktop",
                        r"~\AppData\Local\Packages\5319275A.WhatsAppDesktop_cv1g1gvanyjgm",
                        2.5,
                        &[("LocalState", 2.4), ("LocalCache", 0.1)],
                    ),
                    ("discord", r"~\AppData\Roaming\discord", 1.9, &[("Cache", 1.1), ("Code Cache", 0.3), ("app-1.0.9187", 0.5)]),
                ],
            ),
            (
                "App caches",
                Kind::Caches,
                Hint::Safe,
                &[
                    (
                        "Temp",
                        r"~\AppData\Local\Temp",
                        4.3,
                        &[
                            ("chrome_BITS", 1.2),
                            ("WinGet", 0.9),
                            ("NVIDIA Corporation", 0.6),
                            ("msedge_url_fetcher", 0.4),
                            ("vs_setup", 1.2),
                        ],
                    ),
                    ("npm-cache", r"~\AppData\Local\npm-cache", 2.6, &[("_cacache", 2.5), ("_logs", 0.1)]),
                    ("pip", r"~\AppData\Local\pip", 1.4, &[("cache", 1.4)]),
                    ("Yarn", r"~\AppData\Local\Yarn", 1.1, &[("Cache", 1.1)]),
                    ("go-build", r"~\AppData\Local\go-build", 0.9, &[]),
                    ("D3DSCache", r"~\AppData\Local\D3DSCache", 0.8, &[]),
                    ("CrashDumps", r"~\AppData\Local\CrashDumps", 0.4, &[]),
                    ("ms-playwright", r"~\AppData\Local\ms-playwright", 1.0, &[("chromium-1140", 0.6), ("firefox-1465", 0.4)]),
                ],
            ),
            (
                "App data",
                Kind::AppData,
                Hint::None,
                &[
                    ("Docker", r"~\AppData\Local\Docker", 38.6, &[("wsl", 38.4), ("log", 0.2)]),
                    (
                        "Ubuntu22.04LTS",
                        r"~\AppData\Local\Packages\CanonicalGroupLimited.Ubuntu22.04LTS_79rhkp1fndgsc",
                        12.4,
                        &[("LocalState", 12.4)],
                    ),
                    ("Google", r"~\AppData\Local\Google", 6.8, &[("Chrome", 6.1), ("DriveFS", 0.7)]),
                    (
                        "Microsoft",
                        r"~\AppData\Local\Microsoft",
                        5.2,
                        &[("Edge", 2.3), ("Windows", 1.4), ("Teams", 0.6), ("OneDrive", 0.5), ("Outlook", 0.4)],
                    ),
                    ("JetBrains", r"~\AppData\Local\JetBrains", 2.9, &[("Rider2024.2", 1.9), ("PyCharm2024.2", 1.0)]),
                    ("Spotify", r"~\AppData\Local\Spotify", 2.3, &[("Data", 2.1), ("Storage", 0.2)]),
                    ("Code", r"~\AppData\Roaming\Code", 1.6, &[("User", 0.9), ("Cache", 0.3), ("CachedExtensionVSIXs", 0.4)]),
                    ("Adobe", r"~\AppData\Roaming\Adobe", 1.1, &[("Lightroom", 0.7), ("Common", 0.4)]),
                    ("NVIDIA", r"~\AppData\Local\NVIDIA", 0.9, &[("DXCache", 0.6), ("GLCache", 0.3)]),
                    ("obsidian", r"~\AppData\Roaming\obsidian", 0.4, &[]),
                    ("Mozilla", r"~\AppData\Roaming\Mozilla", 0.8, &[("Firefox", 0.8)]),
                    ("Steam", r"~\AppData\Local\Steam", 0.3, &[]),
                    ("WindowsTerminal", r"~\AppData\Local\Packages\Microsoft.WindowsTerminal_8wekyb3d8bbwe", 0.1, &[]),
                    ("Blender Foundation", r"~\AppData\Roaming\Blender Foundation", 0.5, &[]),
                ],
            ),
            (
                "Developer toolchains",
                Kind::Developer,
                Hint::Partial,
                &[
                    ("Android", r"~\AppData\Local\Android", 7.3, &[("Sdk", 7.3)]),
                    (".gradle", r"~\.gradle", 4.4, &[("caches", 3.6), ("wrapper", 0.8)]),
                    (".rustup", r"~\.rustup", 4.1, &[("toolchains", 3.9), ("downloads", 0.2)]),
                    (".cargo", r"~\.cargo", 3.6, &[("registry", 2.9), ("git", 0.5), ("bin", 0.2)]),
                    (".nuget", r"~\.nuget", 1.6, &[("packages", 1.6)]),
                ],
            ),
            (
                "Hidden folders",
                Kind::AppData,
                Hint::None,
                &[(".vscode", r"~\.vscode", 0.9, &[("extensions", 0.9)]), (".ollama", r"~\.ollama", 0.4, &[])],
            ),
            (
                "Games",
                Kind::Apps,
                Hint::None,
                &[
                    (
                        "Cyberpunk 2077",
                        r"C:\Program Files (x86)\Steam\steamapps\common\Cyberpunk 2077",
                        66.2,
                        &[("archive", 58.9), ("bin", 2.1), ("engine", 1.3), ("r6", 0.9), ("redprelauncher", 3.0)],
                    ),
                    (
                        "Counter-Strike Global Offensive",
                        r"C:\Program Files (x86)\Steam\steamapps\common\Counter-Strike Global Offensive",
                        31.4,
                        &[("game", 30.6), ("bin", 0.8)],
                    ),
                    ("Hades II", r"C:\Program Files\Epic Games\HadesII", 9.8, &[("Content", 9.3), ("Ship", 0.5)]),
                    ("Stardew Valley", r"C:\Program Files (x86)\Steam\steamapps\common\Stardew Valley", 0.6, &[]),
                ],
            ),
            (
                "Apps",
                Kind::Apps,
                Hint::None,
                &[
                    ("Microsoft Visual Studio", r"C:\Program Files\Microsoft Visual Studio", 14.8, &[("2022", 14.6), ("Installer", 0.2)]),
                    ("Unity", r"C:\Program Files\Unity", 9.6, &[("Hub", 9.6)]),
                    ("JetBrains", r"C:\Program Files\JetBrains", 7.4, &[("JetBrains Rider 2024.2", 4.6), ("PyCharm 2024.2", 2.8)]),
                    ("Adobe", r"C:\Program Files\Adobe", 6.9, &[("Adobe Photoshop 2025", 4.1), ("Adobe Lightroom Classic", 2.8)]),
                    ("Microsoft Office", r"C:\Program Files\Microsoft Office", 4.1, &[("root", 4.0), ("Updates", 0.1)]),
                    ("Windows Kits", r"C:\Program Files (x86)\Windows Kits", 3.8, &[("10", 3.8)]),
                    ("Docker", r"C:\Program Files\Docker", 3.2, &[("Docker", 3.2)]),
                    ("NVIDIA Corporation", r"C:\Program Files\NVIDIA Corporation", 2.6, &[("NVIDIA App", 1.4), ("Installer2", 1.2)]),
                    ("Common Files", r"C:\Program Files\Common Files", 1.9, &[]),
                    ("dotnet", r"C:\Program Files\dotnet", 1.6, &[("sdk", 0.9), ("shared", 0.7)]),
                    ("Blender Foundation", r"C:\Program Files\Blender Foundation", 1.2, &[]),
                    ("Google", r"C:\Program Files\Google", 0.6, &[]),
                    ("Microsoft VS Code", r"~\AppData\Local\Programs\Microsoft VS Code", 0.45, &[]),
                    ("Git", r"C:\Program Files\Git", 0.35, &[]),
                    ("Obsidian", r"~\AppData\Local\Programs\Obsidian", 0.4, &[]),
                    ("Mozilla Firefox", r"C:\Program Files\Mozilla Firefox", 0.3, &[]),
                    ("Steam", r"C:\Program Files (x86)\Steam", 0.6, &[]),
                ],
            ),
            ("Recycle Bin", Kind::Trash, Hint::Review, &[("Recycle Bin", r"C:\$Recycle.Bin", 3.4, &[])]),
        ];
        let cats: Vec<Node> = sources.iter().filter_map(|(n, k, h, l)| category(n, *k, *h, l)).collect();
        let sys: [Src; 5] = [
            (
                "Windows",
                r"C:\Windows",
                28.4,
                &[
                    ("WinSxS", 9.8),
                    ("System32", 6.1),
                    ("Installer", 4.2),
                    ("SoftwareDistribution", 2.3),
                    ("SysWOW64", 1.9),
                    ("assembly", 1.4),
                    ("Fonts", 0.9),
                    ("Microsoft.NET", 0.8),
                    ("Temp", 0.6),
                    ("servicing", 0.4),
                ],
            ),
            (
                "ProgramData",
                r"C:\ProgramData",
                14.2,
                &[
                    ("Package Cache", 4.6),
                    ("Microsoft", 3.1),
                    ("DockerDesktop", 2.1),
                    ("Microsoft Visual Studio", 1.8),
                    ("NVIDIA Corporation", 1.3),
                    ("Packages", 0.6),
                    ("chocolatey", 0.7),
                ],
            ),
            ("pagefile.sys", r"C:\pagefile.sys", 16.0, &[]),
            ("hiberfil.sys", r"C:\hiberfil.sys", 12.7, &[]),
            ("swapfile.sys", r"C:\swapfile.sys", 0.25, &[]),
        ];
        let sys_kids: Vec<Node> = sys
            .iter()
            .map(|(n, p, s, sub)| {
                let kids = sub.iter().map(|(c, s)| (c.to_string(), g(*s), true)).collect();
                let is_dir = !n.ends_with(".sys");
                source_node(p, system_name(n).to_string(), g(*s), is_dir, kids, Kind::System, Hint::None, "System and others")
            })
            .collect();
        finish_tree("Windows (C:)".into(), total, free, cats, sys_kids, "Restore points and unreadable", true)
    }

    fn generic_tree(title: String, total: u64, free: u64, root: &str, progress: &(dyn Fn(f32, String) + Sync)) -> Node {
        for i in 1..=6 {
            std::thread::sleep(Duration::from_millis(60));
            progress(i as f32 / 6.0, format!("Measured {} of 12 places", i * 2));
        }
        let used = total.saturating_sub(free).max(g(20.0)) as f64;
        let names: [(&str, f64); 9] = [
            ("SteamLibrary", 0.34),
            ("Backups", 0.21),
            ("Media", 0.16),
            ("Projects", 0.09),
            ("Photos", 0.07),
            ("ISOs", 0.04),
            ("$RECYCLE.BIN", 0.02),
            ("Archive", 0.03),
            ("Temp", 0.01),
        ];
        let kids: Vec<Node> = names
            .iter()
            .map(|(n, share)| {
                let path = join(root, n);
                let size = (used * share) as u64;
                let (kind, hint) = generic_kind(n);
                let sub = synth_children(&path, size).into_iter().map(|c| (c.name, c.size, c.is_dir)).collect();
                source_node(&path, n.to_string(), size, true, sub, kind, hint, &title)
            })
            .collect();
        finish_tree(title, total, free, kids, vec![], "Unreadable", false)
    }

    fn system_name(n: &str) -> &str {
        match n {
            "pagefile.sys" => "Page file",
            "hiberfil.sys" => "Hibernation file",
            "swapfile.sys" => "Swap file",
            other => other,
        }
    }

    fn synth_children(path: &str, size: u64) -> Vec<Node> {
        const POOL: [&str; 20] = [
            "bin",
            "lib",
            "data",
            "cache",
            "logs",
            "assets",
            "resources",
            "x64",
            "Update",
            "Packages",
            "plugins",
            "locales",
            "shaders",
            "backup",
            "content",
            "config",
            "media",
            "modules",
            "runtime",
            "archive.pak",
        ];
        let h = hash(path);
        let count = 5 + (h % 9) as usize;
        let mut weights: Vec<f64> = (0..count).map(|i| 0.62f64.powi(i as i32) * (0.6 + ((h >> (i * 3)) % 8) as f64 / 10.0)).collect();
        let sum: f64 = weights.iter().sum();
        weights.iter_mut().for_each(|w| *w /= sum);
        (0..count)
            .map(|i| {
                let name = POOL[((h >> (i * 5)) as usize + i * 7) % POOL.len()].to_string();
                let p = join(path, &name);
                let mut n = Node::new(p.clone(), name.clone(), Some(p), (size as f64 * weights[i]) as u64, Kind::User, Hint::None, "");
                n.loaded = false;
                n.is_dir = !name.contains('.');
                n
            })
            .fold(Vec::<Node>::new(), |mut acc, n| {
                if let Some(e) = acc.iter_mut().find(|e| e.name == n.name) {
                    e.size += n.size;
                } else {
                    acc.push(n);
                }
                acc
            })
    }

    impl Backend for Mock {
        fn build(&self, target: &Target, progress: &(dyn Fn(f32, String) + Sync)) -> Node {
            match target {
                Target::Volume { system: true, total, free, .. } => system_tree(*total, *free, progress),
                Target::Volume { title, total, free, mount, .. } => generic_tree(title.clone(), *total, *free, mount, progress),
                Target::Folder(p) => generic_tree(file_name(p), 0, 0, p, progress),
            }
        }

        fn children(&self, node: &Node) -> Vec<Node> {
            std::thread::sleep(Duration::from_millis(150));
            let path = node.path.clone().unwrap_or_default();
            synth_children(&path, node.size)
                .into_iter()
                .map(|mut c| {
                    c.kind = node.kind;
                    c.hint = node.hint;
                    c.category = node.category.clone();
                    c
                })
                .collect()
        }

        fn clean_candidates(&self) -> Vec<CleanItem> {
            std::thread::sleep(Duration::from_millis(400));
            let removed = REMOVED.lock();
            let list: [(CleanKind, &str, &str, f64); 20] = [
                (CleanKind::Temporary, "Temporary files", r"~\AppData\Local\Temp", 4.31),
                (CleanKind::PackageCaches, "npm", r"~\AppData\Local\npm-cache", 2.62),
                (CleanKind::Caches, "Chrome", r"~\AppData\Local\Google\Chrome\User Data\Default\Cache", 2.41),
                (CleanKind::PackageCaches, "Gradle", r"~\.gradle\caches", 1.83),
                (CleanKind::PackageCaches, "pip", r"~\AppData\Local\pip\Cache", 1.42),
                (CleanKind::PackageCaches, "NuGet", r"~\AppData\Local\NuGet\v3-cache", 1.38),
                (CleanKind::Caches, "Edge", r"~\AppData\Local\Microsoft\Edge\User Data\Default\Cache", 1.12),
                (CleanKind::PackageCaches, "Yarn", r"~\AppData\Local\Yarn\Cache", 1.08),
                (CleanKind::PackageCaches, "Playwright", r"~\AppData\Local\ms-playwright", 0.97),
                (CleanKind::Caches, "NVIDIA shader cache", r"~\AppData\Local\NVIDIA\DXCache", 0.92),
                (CleanKind::PackageCaches, "Go build", r"~\AppData\Local\go-build", 0.89),
                (CleanKind::Caches, "DirectX shader cache", r"~\AppData\Local\D3DSCache", 0.81),
                (CleanKind::Caches, "discord", r"~\AppData\Roaming\discord\Cache", 0.61),
                (CleanKind::Logs, "Windows error reports", r"~\AppData\Local\Microsoft\Windows\WER", 0.42),
                (CleanKind::Logs, "Crash dumps", r"~\AppData\Local\CrashDumps", 0.36),
                (CleanKind::Caches, "Code", r"~\AppData\Roaming\Code\Cache", 0.31),
                (CleanKind::Developer, "Visual Studio caches", r"~\AppData\Local\Microsoft\VisualStudio", 0.27),
                (CleanKind::Caches, "Spotify", r"~\AppData\Local\Spotify\Data", 0.24),
                (CleanKind::Installers, "VisualStudioSetup.exe", r"~\Downloads\VisualStudioSetup.exe", 0.004),
                (CleanKind::Trash, "Recycle Bin", r"C:\$Recycle.Bin", 3.4),
            ];
            list.iter()
                .filter(|(_, _, p, _)| !removed.contains(&p.replace("~", HOME)))
                .map(|(k, n, p, s)| {
                    let mut i = CleanItem::new(*k, n, vec![p.replace("~", HOME)], *k != CleanKind::Installers, None);
                    i.size = g(*s);
                    i
                })
                .collect()
        }

        fn clean(&self, items: &[CleanItem]) -> (u64, usize) {
            std::thread::sleep(Duration::from_millis(500));
            let mut removed = REMOVED.lock();
            for i in items {
                removed.extend(i.targets.iter().cloned());
            }
            (items.iter().map(|i| i.size).sum(), 0)
        }

        fn reveal(&self, _path: &str) {}

        fn recycle(&self, path: &str) -> Result<(), String> {
            REMOVED.lock().insert(path.to_string());
            Ok(())
        }

        fn home(&self) -> String {
            HOME.to_string()
        }
    }
}

// ---------- parallel directory walk ----------

#[cfg(any(windows, test))]
mod walk {
    use parking_lot::Mutex;
    use std::collections::HashSet;
    use std::fs::{self, Metadata};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
    use std::time::{Duration, SystemTime};

    #[derive(Default, Clone, Debug)]
    pub struct Measured {
        pub bytes: u64,
        pub children: Vec<(String, u64, bool)>,
        #[cfg_attr(not(windows), allow(dead_code))]
        pub denied: bool,
    }

    pub struct Opts<'a> {
        pub skip: &'a HashSet<String>,
        pub older: Option<SystemTime>,
        pub cluster: u64,
    }

    struct Slot {
        job: usize,
        name: String,
        is_dir: bool,
        bytes: AtomicU64,
    }

    pub fn key(p: &Path) -> String {
        p.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase()
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn is_real_dir(p: &Path) -> bool {
        fs::symlink_metadata(p).map(|m| m.is_dir() && !m.file_type().is_symlink()).unwrap_or(false)
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn list(p: &Path) -> Vec<PathBuf> {
        let Ok(rd) = fs::read_dir(p) else { return vec![] };
        rd.flatten()
            .filter(|e| e.file_type().map(|t| !t.is_symlink()).unwrap_or(false))
            .filter(|e| !e.file_name().to_string_lossy().eq_ignore_ascii_case("desktop.ini"))
            .map(|e| e.path())
            .collect()
    }

    fn counted(m: &Metadata, opts: &Opts) -> bool {
        match opts.older {
            Some(cut) => m.modified().map(|t| t < cut).unwrap_or(false),
            None => true,
        }
    }

    #[cfg(windows)]
    pub fn alloc(m: &Metadata, path: &Path, cluster: u64) -> u64 {
        use std::os::windows::ffi::OsStrExt;
        use std::os::windows::fs::MetadataExt;
        const OFFLINE: u32 = 0x1000;
        const RECALL_ON_OPEN: u32 = 0x4_0000;
        const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
        const SPARSE: u32 = 0x200;
        const COMPRESSED: u32 = 0x800;
        let a = m.file_attributes();
        if a & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0 {
            return 0;
        }
        if a & (SPARSE | COMPRESSED) != 0 {
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
            let mut high = 0u32;
            let low = unsafe {
                windows::Win32::Storage::FileSystem::GetCompressedFileSizeW(windows::core::PCWSTR(wide.as_ptr()), Some(&mut high))
            };
            if low != u32::MAX {
                return ((high as u64) << 32) | low as u64;
            }
        }
        m.file_size().div_ceil(cluster.max(1)) * cluster.max(1)
    }

    #[cfg(not(windows))]
    pub fn alloc(m: &Metadata, _path: &Path, _cluster: u64) -> u64 {
        use std::os::unix::fs::MetadataExt;
        m.blocks() * 512
    }

    pub fn measure_all(jobs: &[PathBuf], opts: &Opts, progress: &(dyn Fn(usize, usize) + Sync)) -> Vec<Measured> {
        let n = jobs.len();
        let mut slots: Vec<Slot> = vec![];
        let mut stack: Vec<(PathBuf, usize)> = vec![];
        let job_left: Vec<AtomicUsize> = (0..n).map(|_| AtomicUsize::new(0)).collect();
        let job_bytes: Vec<AtomicU64> = (0..n).map(|_| AtomicU64::new(0)).collect();
        let denied: Vec<AtomicBool> = (0..n).map(|_| AtomicBool::new(false)).collect();
        for (j, p) in jobs.iter().enumerate() {
            let Ok(meta) = fs::symlink_metadata(p) else {
                denied[j].store(true, Relaxed);
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if !meta.is_dir() {
                if counted(&meta, opts) {
                    job_bytes[j].store(alloc(&meta, p, opts.cluster), Relaxed);
                }
                continue;
            }
            let Ok(rd) = fs::read_dir(p) else {
                denied[j].store(true, Relaxed);
                continue;
            };
            for e in rd.flatten() {
                let Ok(ft) = e.file_type() else { continue };
                if ft.is_symlink() {
                    continue;
                }
                let name = e.file_name().to_string_lossy().into_owned();
                if ft.is_dir() {
                    let path = e.path();
                    slots.push(Slot { job: j, name, is_dir: true, bytes: AtomicU64::new(0) });
                    if opts.skip.is_empty() || !opts.skip.contains(&key(&path)) {
                        stack.push((path, slots.len() - 1));
                        job_left[j].fetch_add(1, Relaxed);
                    }
                } else if let Ok(m) = e.metadata() {
                    let size = if counted(&m, opts) { alloc(&m, &e.path(), opts.cluster) } else { 0 };
                    slots.push(Slot { job: j, name, is_dir: false, bytes: AtomicU64::new(size) });
                }
            }
        }
        let done = AtomicUsize::new(job_left.iter().filter(|l| l.load(Relaxed) == 0).count());
        progress(done.load(Relaxed), n);
        let pending = AtomicUsize::new(stack.len());
        let queue = Mutex::new(stack);
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).saturating_mul(2).clamp(4, 32);
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    let mut local: Vec<(PathBuf, usize)> = vec![];
                    loop {
                        let next = queue.lock().pop();
                        let Some((dir, slot)) = next else {
                            if pending.load(Relaxed) == 0 {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(1));
                            continue;
                        };
                        let job = slots[slot].job;
                        match fs::read_dir(&dir) {
                            Ok(rd) => {
                                let mut sum = 0u64;
                                for e in rd.flatten() {
                                    let Ok(ft) = e.file_type() else { continue };
                                    if ft.is_symlink() {
                                        continue;
                                    }
                                    if ft.is_dir() {
                                        let p = e.path();
                                        if opts.skip.is_empty() || !opts.skip.contains(&key(&p)) {
                                            local.push((p, slot));
                                        }
                                    } else if let Ok(m) = e.metadata()
                                        && counted(&m, opts)
                                    {
                                        sum += alloc(&m, &e.path(), opts.cluster);
                                    }
                                }
                                slots[slot].bytes.fetch_add(sum, Relaxed);
                                if !local.is_empty() {
                                    pending.fetch_add(local.len(), Relaxed);
                                    job_left[job].fetch_add(local.len(), Relaxed);
                                    queue.lock().append(&mut local);
                                }
                            }
                            Err(_) => denied[job].store(true, Relaxed),
                        }
                        if job_left[job].fetch_sub(1, Relaxed) == 1 {
                            let d = done.fetch_add(1, Relaxed) + 1;
                            progress(d, n);
                        }
                        pending.fetch_sub(1, Relaxed);
                    }
                });
            }
        });
        let mut out: Vec<Measured> =
            (0..n).map(|j| Measured { bytes: job_bytes[j].load(Relaxed), children: vec![], denied: denied[j].load(Relaxed) }).collect();
        for s in slots {
            let b = s.bytes.into_inner();
            let m = &mut out[s.job];
            m.bytes += b;
            if b > 0 {
                m.children.push((s.name, b, s.is_dir));
            }
        }
        out
    }
}

// ---------- Windows backend ----------

#[cfg(windows)]
mod win {
    use super::walk::{self, Measured, Opts};
    use super::*;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime};

    pub struct Win;

    fn s(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    fn env_path(var: &str, fallback: &str) -> PathBuf {
        std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(fallback))
    }

    fn cluster(root: &str) -> u64 {
        let wide: Vec<u16> = root.encode_utf16().chain(Some(0)).collect();
        let (mut spc, mut bps) = (0u32, 0u32);
        let ok = unsafe {
            windows::Win32::Storage::FileSystem::GetDiskFreeSpaceW(
                windows::core::PCWSTR(wide.as_ptr()),
                Some(&mut spc),
                Some(&mut bps),
                None,
                None,
            )
        };
        if ok.is_ok() && spc > 0 && bps > 0 { spc as u64 * bps as u64 } else { 4096 }
    }

    pub fn pretty(folder: &str) -> String {
        let mut n = folder.to_string();
        if let Some(i) = n.rfind('_')
            && n.len() - i == 14
            && n[i + 1..].chars().all(|c| c.is_ascii_alphanumeric())
        {
            n.truncate(i);
        }
        if let Some((pre, rest)) = n.split_once('.')
            && !rest.is_empty()
            && !pre.is_empty()
            && !pre.contains(' ')
        {
            return rest.to_string();
        }
        n
    }

    fn name_of(p: &Path) -> String {
        p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| s(p))
    }

    struct Source {
        category: &'static str,
        kind: Kind,
        hint: Hint,
        paths: Vec<PathBuf>,
    }

    const CHAT_WORDS: [&str; 13] = [
        "discord",
        "telegram",
        "whatsapp",
        "slack",
        "signal",
        "teams",
        "zalo",
        "viber",
        "skype",
        "messenger",
        "wechat",
        "element",
        "kakaotalk",
    ];

    fn is_chat(name: &str) -> bool {
        let l = name.to_lowercase();
        l == "line" || CHAT_WORDS.iter().any(|w| l.contains(w))
    }

    const CACHE_DIRS: [&str; 12] = [
        "Temp",
        "npm-cache",
        "pip",
        "Yarn",
        "pnpm-cache",
        "go-build",
        "D3DSCache",
        "CrashDumps",
        "ms-playwright",
        "node-gyp",
        "uv",
        "deno",
    ];

    const TOOLCHAINS: [&str; 30] = [
        ".cargo",
        ".rustup",
        ".npm",
        ".gradle",
        ".m2",
        ".nuget",
        ".vscode",
        ".cursor",
        ".android",
        ".dotnet",
        ".docker",
        ".bun",
        ".deno",
        ".pyenv",
        ".conda",
        ".cache",
        ".local",
        ".gem",
        ".pub-cache",
        ".flutter",
        ".expo",
        ".konan",
        ".platformio",
        ".windsurf",
        ".vscode-server",
        "go",
        "scoop",
        "miniconda3",
        "anaconda3",
        ".sdkman",
    ];

    const HOME_STANDARD: [&str; 14] = [
        "Desktop",
        "Documents",
        "Downloads",
        "Pictures",
        "Videos",
        "Music",
        "AppData",
        "Contacts",
        "Favorites",
        "Links",
        "Saved Games",
        "Searches",
        "3D Objects",
        "MicrosoftEdgeBackups",
    ];

    fn game_libraries(pf: &Path, pf86: &Path, drive: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let containers = [
            pf86.join(r"Steam\steamapps\common"),
            pf.join(r"Steam\steamapps\common"),
            pf.join("Epic Games"),
            pf.join("EA Games"),
            pf86.join(r"Ubisoft\Ubisoft Game Launcher\games"),
            pf86.join(r"GOG Galaxy\Games"),
            drive.join("XboxGames"),
            drive.join("Riot Games"),
            drive.join("SteamLibrary").join(r"steamapps\common"),
        ];
        let mut games = vec![];
        let mut skip = vec![];
        for c in containers {
            if walk::is_real_dir(&c) {
                games.extend(walk::list(&c).into_iter().filter(|p| walk::is_real_dir(p)));
                skip.push(c);
            }
        }
        (games, skip)
    }

    fn system_tree(target: &Target, progress: &(dyn Fn(f32, String) + Sync)) -> Node {
        let Target::Volume { title, mount, total, free, .. } = target else { unreachable!() };
        let drive = PathBuf::from(mount);
        let home = dirs::home_dir().unwrap_or_else(|| drive.join(r"Users\Default"));
        let local = dirs::data_local_dir().unwrap_or_else(|| home.join(r"AppData\Local"));
        let roaming = dirs::data_dir().unwrap_or_else(|| home.join(r"AppData\Roaming"));
        let locallow = home.join(r"AppData\LocalLow");
        let windir = env_path("SystemRoot", r"C:\Windows");
        let pf = env_path("ProgramFiles", r"C:\Program Files");
        let pf86 = env_path("ProgramFiles(x86)", r"C:\Program Files (x86)");
        let pdata = env_path("ProgramData", r"C:\ProgramData");
        let users = home.parent().map(Path::to_path_buf).unwrap_or_else(|| drive.join("Users"));

        let mut projects = vec![];
        let mut toolchains = vec![];
        let mut hidden = vec![];
        let mut onedrive = vec![];
        for p in walk::list(&home) {
            if !walk::is_real_dir(&p) {
                continue;
            }
            let name = name_of(&p);
            if name.starts_with("OneDrive") {
                onedrive.push(p);
            } else if HOME_STANDARD.iter().any(|s| s.eq_ignore_ascii_case(&name)) {
                continue;
            } else if TOOLCHAINS.iter().any(|t| t.eq_ignore_ascii_case(&name)) {
                toolchains.push(p);
            } else if name.starts_with('.') {
                hidden.push(p);
            } else {
                projects.push(p);
            }
        }
        if walk::is_real_dir(&local.join("Android")) {
            toolchains.push(local.join("Android"));
        }

        let mut chats = vec![];
        let mut app_data = vec![];
        let mut caches = vec![];
        let mut apps = vec![];
        for base in [&roaming, &local, &locallow] {
            for p in walk::list(base) {
                let name = name_of(&p);
                if base == &local {
                    if CACHE_DIRS.iter().any(|c| c.eq_ignore_ascii_case(&name)) {
                        caches.push(p);
                        continue;
                    }
                    if ["Packages", "Programs", "Android"].iter().any(|c| c.eq_ignore_ascii_case(&name)) {
                        continue;
                    }
                }
                if is_chat(&name) { chats.push(p) } else { app_data.push(p) }
            }
        }
        for p in walk::list(&local.join("Packages")) {
            if is_chat(&name_of(&p)) { chats.push(p) } else { app_data.push(p) }
        }
        apps.extend(walk::list(&local.join("Programs")));

        let (games, game_skip) = game_libraries(&pf, &pf86, &drive);
        let mut skip_keys: HashSet<String> = game_skip.iter().map(|p| walk::key(p)).collect();
        let excluded_apps = ["WindowsApps", "ModifiableWindowsApps"];
        for base in [&pf, &pf86] {
            if pf86 == pf && base == &pf86 {
                continue;
            }
            for p in walk::list(base) {
                let name = name_of(&p);
                if excluded_apps.iter().any(|e| e.eq_ignore_ascii_case(&name)) || game_skip.contains(&p) {
                    continue;
                }
                apps.push(p);
            }
        }

        let mut others = vec![];
        let mut sys_files = vec![];
        let skip_root = [
            "Windows",
            "Program Files",
            "Program Files (x86)",
            "ProgramData",
            "Users",
            "System Volume Information",
            "Recovery",
            "Config.Msi",
        ];
        for p in walk::list(&drive) {
            let name = name_of(&p);
            let lower = name.to_lowercase();
            if walk::is_real_dir(&p) {
                if name.starts_with('$')
                    || skip_root.iter().any(|r| r.eq_ignore_ascii_case(&name))
                    || [&windir, &pf, &pf86, &pdata, &users].iter().any(|x| walk::key(x) == walk::key(&p))
                    || game_skip.iter().any(|g| walk::key(g) == walk::key(&p) || walk::key(g).starts_with(&(walk::key(&p) + "\\")))
                {
                    continue;
                }
                others.push(p);
            } else if lower.ends_with(".sys") {
                sys_files.push(p);
            }
        }
        let mut other_users = vec![];
        for p in walk::list(&users) {
            if walk::key(&p) != walk::key(&home) && walk::is_real_dir(&p) {
                other_users.push(p);
            }
        }
        let recycle = vec![drive.join("$Recycle.Bin")];
        let downloads = dirs::download_dir().unwrap_or_else(|| home.join("Downloads"));
        let documents = dirs::document_dir().unwrap_or_else(|| home.join("Documents"));
        let desktop = dirs::desktop_dir().unwrap_or_else(|| home.join("Desktop"));
        let pictures = dirs::picture_dir().unwrap_or_else(|| home.join("Pictures"));
        let videos = dirs::video_dir().unwrap_or_else(|| home.join("Videos"));
        let music = dirs::audio_dir().unwrap_or_else(|| home.join("Music"));
        let saved_games = home.join("Saved Games");

        let sources = [
            Source { category: "Projects and code", kind: Kind::User, hint: Hint::None, paths: projects },
            Source {
                category: "Documents and downloads",
                kind: Kind::User,
                hint: Hint::Review,
                paths: vec![documents, downloads.clone(), desktop],
            },
            Source { category: "Photos and media", kind: Kind::User, hint: Hint::None, paths: vec![pictures, videos, music] },
            Source { category: "OneDrive files", kind: Kind::User, hint: Hint::None, paths: onedrive },
            Source { category: "Chats", kind: Kind::User, hint: Hint::None, paths: chats },
            Source { category: "App caches", kind: Kind::Caches, hint: Hint::Safe, paths: caches },
            Source { category: "App data", kind: Kind::AppData, hint: Hint::None, paths: app_data },
            Source { category: "Developer toolchains", kind: Kind::Developer, hint: Hint::Partial, paths: toolchains },
            Source { category: "Hidden folders", kind: Kind::AppData, hint: Hint::None, paths: hidden },
            Source { category: "Other folders", kind: Kind::AppData, hint: Hint::None, paths: others },
            Source { category: "Games", kind: Kind::Apps, hint: Hint::None, paths: games.into_iter().chain(Some(saved_games)).collect() },
            Source { category: "Apps", kind: Kind::Apps, hint: Hint::None, paths: apps },
            Source { category: "Other users", kind: Kind::User, hint: Hint::None, paths: other_users },
            Source { category: "Recycle Bin", kind: Kind::Trash, hint: Hint::Review, paths: recycle },
        ];

        let mut jobs: Vec<(isize, PathBuf)> = vec![];
        let mut seen: HashSet<String> = HashSet::new();
        for (i, src) in sources.iter().enumerate() {
            for p in &src.paths {
                if p.exists() && seen.insert(walk::key(p)) {
                    jobs.push((i as isize, p.clone()));
                }
            }
        }
        for p in [&windir, &pdata] {
            if seen.insert(walk::key(p)) {
                jobs.push((-1, p.clone()));
            }
        }
        for p in &sys_files {
            jobs.push((-1, p.clone()));
        }
        skip_keys.retain(|k| !k.is_empty());
        let paths: Vec<PathBuf> = jobs.iter().map(|j| j.1.clone()).collect();
        let opts = Opts { skip: &skip_keys, older: None, cluster: cluster(mount) };
        let report = |d: usize, n: usize| progress(d as f32 / n.max(1) as f32, format!("Measured {d} of {n} places"));
        let results = walk::measure_all(&paths, &opts, &report);

        let mut grouped: Vec<Vec<Node>> = vec![vec![]; sources.len()];
        let mut sys_kids: Vec<Node> = vec![];
        for ((src, path), r) in jobs.iter().zip(results) {
            let Measured { bytes, children, .. } = r;
            let ps = s(path);
            let is_dir = walk::is_real_dir(path);
            if *src < 0 {
                let name = match name_of(path).to_lowercase().as_str() {
                    "pagefile.sys" => "Page file".to_string(),
                    "hiberfil.sys" => "Hibernation file".to_string(),
                    "swapfile.sys" => "Swap file".to_string(),
                    _ => name_of(path),
                };
                let kids = if is_dir { children } else { vec![] };
                sys_kids.push(source_node(&ps, name, bytes, is_dir, kids, Kind::System, Hint::None, "System and others"));
                continue;
            }
            if bytes == 0 {
                continue;
            }
            let i = *src as usize;
            let sc = &sources[i];
            let raw = name_of(path);
            let name = match sc.category {
                "App data" | "App caches" | "Chats" => pretty(&raw),
                "Recycle Bin" => "Recycle Bin".to_string(),
                _ => raw,
            };
            let hint = if walk::key(path) == walk::key(&downloads) {
                Hint::Review
            } else if sc.category == "Documents and downloads" {
                Hint::None
            } else {
                sc.hint
            };
            grouped[i].push(source_node(&ps, name, bytes, is_dir, children, sc.kind, hint, sc.category));
        }
        let mut categories = vec![];
        for (i, kids) in grouped.into_iter().enumerate() {
            if kids.is_empty() {
                continue;
            }
            let sc = &sources[i];
            let mut cat = Node::new(
                format!("cat:{}", sc.category),
                sc.category,
                None,
                kids.iter().map(|k| k.size).sum(),
                sc.kind,
                sc.hint,
                sc.category,
            );
            cat.children = kids;
            cat.children.sort_by_key(|n| std::cmp::Reverse(n.size));
            categories.push(cat);
        }
        let used = total.saturating_sub(*free);
        let others_total: u64 = categories.iter().map(|c| c.size).sum::<u64>()
            + sys_kids
                .iter()
                .filter(|k| walk::key(Path::new(k.path.as_deref().unwrap_or(""))) != walk::key(&windir))
                .map(|k| k.size)
                .sum::<u64>();
        if let Some(w) = sys_kids.iter_mut().find(|k| walk::key(Path::new(k.path.as_deref().unwrap_or(""))) == walk::key(&windir)) {
            w.size = w.size.min(used.saturating_sub(others_total));
        }
        finish_tree(title.clone(), *total, *free, categories, sys_kids, "Restore points and unreadable", true)
    }

    fn generic_tree(target: &Target, progress: &(dyn Fn(f32, String) + Sync)) -> Node {
        let (root, title, total, free) = match target {
            Target::Volume { mount, title, total, free, .. } => (PathBuf::from(mount), title.clone(), *total, *free),
            Target::Folder(p) => (PathBuf::from(p), name_of(Path::new(p)), 0, 0),
        };
        let paths: Vec<PathBuf> = walk::list(&root);
        let skip = HashSet::new();
        let opts = Opts { skip: &skip, older: None, cluster: cluster(&s(&root)[..3.min(s(&root).len())]) };
        let report = |d: usize, n: usize| progress(d as f32 / n.max(1) as f32, format!("Measured {d} of {n} places"));
        let results = walk::measure_all(&paths, &opts, &report);
        let mut kids = vec![];
        for (p, r) in paths.iter().zip(results) {
            if r.bytes == 0 {
                continue;
            }
            let name = name_of(p);
            let (kind, hint) = generic_kind(&name);
            let name = if name.eq_ignore_ascii_case("$recycle.bin") { "Recycle Bin".to_string() } else { name };
            kids.push(source_node(&s(p), name, r.bytes, walk::is_real_dir(p), r.children, kind, hint, &title));
        }
        finish_tree(title, total, free, kids, vec![], "Unreadable", false)
    }

    fn running_exes() -> HashSet<String> {
        use sysinfo::{ProcessesToUpdate, System};
        let Ok(mut sys) = System::new() else { return HashSet::new() };
        sys.refresh_processes(ProcessesToUpdate::All, true);
        sys.processes().values().map(|p| p.name().to_string_lossy().to_lowercase()).collect()
    }

    fn candidates() -> Vec<CleanItem> {
        let home = dirs::home_dir().unwrap_or_default();
        let local = dirs::data_local_dir().unwrap_or_else(|| home.join(r"AppData\Local"));
        let roaming = dirs::data_dir().unwrap_or_else(|| home.join(r"AppData\Roaming"));
        let mut out: Vec<CleanItem> = vec![];
        let mut add = |kind: CleanKind, name: &str, paths: Vec<PathBuf>, contents: bool, older: Option<u64>, exe: Option<&str>| {
            let existing: Vec<String> = paths.iter().filter(|p| p.exists()).map(|p| s(p)).collect();
            if existing.is_empty() {
                return;
            }
            let mut item = CleanItem::new(kind, name, existing, contents, older);
            item.blocked_by = exe.map(|e| e.to_string());
            out.push(item);
        };
        let package: [(&str, Vec<PathBuf>); 15] = [
            ("npm", vec![local.join("npm-cache")]),
            ("pnpm", vec![local.join(r"pnpm\store"), local.join("pnpm-cache")]),
            ("Yarn", vec![local.join(r"Yarn\Cache")]),
            ("Bun", vec![home.join(r".bun\install\cache")]),
            ("pip", vec![local.join(r"pip\Cache"), local.join(r"pip\cache")]),
            ("uv", vec![local.join(r"uv\cache")]),
            ("Cargo", vec![home.join(r".cargo\registry\cache"), home.join(r".cargo\git\db")]),
            ("Go build", vec![local.join("go-build")]),
            ("Gradle", vec![home.join(r".gradle\caches")]),
            ("NuGet", vec![local.join(r"NuGet\v3-cache"), local.join(r"NuGet\plugins-cache"), local.join(r"NuGet\Cache")]),
            ("Deno", vec![local.join("deno")]),
            ("Playwright", vec![local.join("ms-playwright")]),
            ("node-gyp", vec![local.join(r"node-gyp\Cache")]),
            ("TypeScript", vec![local.join(r"Microsoft\TypeScript")]),
            ("Scoop", vec![home.join(r"scoop\cache")]),
        ];
        let mut claimed: HashSet<String> = HashSet::new();
        for (name, paths) in package {
            paths.iter().for_each(|p| {
                claimed.insert(walk::key(p));
            });
            add(CleanKind::PackageCaches, name, paths, true, None, None);
        }
        let chromium = |base: PathBuf| -> Vec<PathBuf> {
            walk::list(&base)
                .into_iter()
                .filter(|p| {
                    let n = name_of(p);
                    n == "Default" || n.starts_with("Profile ")
                })
                .flat_map(|p| ["Cache", "Code Cache", "GPUCache", r"Service Worker\CacheStorage"].map(|c| p.join(c)))
                .collect()
        };
        add(CleanKind::Caches, "Chrome", chromium(local.join(r"Google\Chrome\User Data")), true, None, Some("chrome.exe"));
        add(CleanKind::Caches, "Edge", chromium(local.join(r"Microsoft\Edge\User Data")), true, None, Some("msedge.exe"));
        add(CleanKind::Caches, "Brave", chromium(local.join(r"BraveSoftware\Brave-Browser\User Data")), true, None, Some("brave.exe"));
        add(CleanKind::Caches, "Vivaldi", chromium(local.join(r"Vivaldi\User Data")), true, None, Some("vivaldi.exe"));
        let firefox: Vec<PathBuf> = walk::list(&local.join(r"Mozilla\Firefox\Profiles")).into_iter().map(|p| p.join("cache2")).collect();
        add(CleanKind::Caches, "Firefox", firefox, true, None, Some("firefox.exe"));
        add(CleanKind::Caches, "Internet cache", vec![local.join(r"Microsoft\Windows\INetCache")], true, None, None);
        add(CleanKind::Caches, "DirectX shader cache", vec![local.join("D3DSCache")], true, None, None);
        add(
            CleanKind::Caches,
            "NVIDIA shader cache",
            vec![
                local.join(r"NVIDIA\DXCache"),
                local.join(r"NVIDIA\GLCache"),
                home.join(r"AppData\LocalLow\NVIDIA\PerDriverVersion\DXCache"),
            ],
            true,
            None,
            None,
        );
        add(
            CleanKind::Caches,
            "AMD shader cache",
            vec![local.join(r"AMD\DxCache"), local.join(r"AMD\GLCache"), local.join(r"AMD\DxcCache")],
            true,
            None,
            None,
        );
        add(CleanKind::Caches, "Spotify", vec![local.join(r"Spotify\Data")], true, None, Some("spotify.exe"));
        for p in walk::list(&roaming) {
            let targets: Vec<PathBuf> =
                ["Cache", "Code Cache", "GPUCache", "DawnCache", "DawnGraphiteCache"].iter().map(|c| p.join(c)).collect();
            if targets.iter().any(|t| walk::is_real_dir(t)) && !claimed.contains(&walk::key(&p)) {
                let name = name_of(&p);
                let exe = format!("{}.exe", name.to_lowercase());
                add(CleanKind::Caches, &name, targets, true, None, Some(&exe));
            }
        }
        add(
            CleanKind::Logs,
            "Windows error reports",
            vec![local.join(r"Microsoft\Windows\WER\ReportArchive"), local.join(r"Microsoft\Windows\WER\ReportQueue")],
            true,
            None,
            None,
        );
        add(CleanKind::Logs, "Crash dumps", vec![local.join("CrashDumps")], true, None, None);
        let vs: Vec<PathBuf> =
            walk::list(&local.join(r"Microsoft\VisualStudio")).into_iter().map(|p| p.join("ComponentModelCache")).collect();
        add(CleanKind::Developer, "Visual Studio caches", vs, true, None, Some("devenv.exe"));
        add(CleanKind::Developer, "Android build cache", vec![home.join(r".android\cache")], true, None, None);
        add(CleanKind::Temporary, "Temporary files", vec![std::env::temp_dir()], true, Some(3), None);
        let downloads = dirs::download_dir().unwrap_or_else(|| home.join("Downloads"));
        for p in walk::list(&downloads) {
            let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if ["exe", "msi", "msix", "msixbundle", "appx", "iso"].contains(&ext.as_str()) && p.is_file() {
                add(CleanKind::Installers, &name_of(&p), vec![p.clone()], false, None, None);
            }
        }
        let drive = env_path("SystemDrive", "C:");
        add(CleanKind::Trash, "Recycle Bin", vec![PathBuf::from(format!("{}\\$Recycle.Bin", drive.display()))], true, None, None);

        let running = running_exes();
        for item in &mut out {
            let name = item.name.clone();
            item.blocked_by = item.blocked_by.take().filter(|e| running.contains(e)).map(|_| name);
        }
        out
    }

    fn remove_path(p: &Path) -> Result<(), std::io::Error> {
        let m = std::fs::symlink_metadata(p)?;
        if m.is_dir() && !m.file_type().is_symlink() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) }
    }

    fn size_of(p: &Path) -> u64 {
        let skip = HashSet::new();
        walk::measure_all(&[p.to_path_buf()], &Opts { skip: &skip, older: None, cluster: 4096 }, &|_, _| {})[0].bytes
    }

    fn remove_older(dir: &Path, cut: SystemTime, freed: &mut u64, failures: &mut usize) {
        for p in walk::list(dir) {
            let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
            if m.is_dir() {
                remove_older(&p, cut, freed, failures);
            } else if m.modified().map(|t| t < cut).unwrap_or(false) {
                match std::fs::remove_file(&p) {
                    Ok(_) => *freed += m.len(),
                    Err(_) => *failures += 1,
                }
            }
        }
    }

    impl Backend for Win {
        fn build(&self, target: &Target, progress: &(dyn Fn(f32, String) + Sync)) -> Node {
            match target {
                Target::Volume { system: true, .. } => system_tree(target, progress),
                _ => generic_tree(target, progress),
            }
        }

        fn children(&self, node: &Node) -> Vec<Node> {
            let Some(path) = node.path.clone() else { return vec![] };
            let skip = HashSet::new();
            let root = &path[..3.min(path.len())];
            let r = walk::measure_all(&[PathBuf::from(&path)], &Opts { skip: &skip, older: None, cluster: cluster(root) }, &|_, _| {});
            r.into_iter()
                .next()
                .map(|m| m.children)
                .unwrap_or_default()
                .into_iter()
                .filter(|c| c.1 > 0)
                .map(|(name, size, is_dir)| {
                    let p = join(&path, &name);
                    let mut n = Node::new(p.clone(), name, Some(p), size, node.kind, node.hint, &node.category);
                    n.loaded = false;
                    n.is_dir = is_dir;
                    n
                })
                .collect()
        }

        fn clean_candidates(&self) -> Vec<CleanItem> {
            let mut items = candidates();
            let skip = HashSet::new();
            let cut = SystemTime::now() - Duration::from_secs(3 * 86400);
            let mut paths: Vec<PathBuf> = vec![];
            let mut owner: Vec<usize> = vec![];
            for (i, it) in items.iter().enumerate() {
                if it.older_than_days.is_none() {
                    for t in &it.targets {
                        paths.push(PathBuf::from(t));
                        owner.push(i);
                    }
                }
            }
            let results = walk::measure_all(&paths, &Opts { skip: &skip, older: None, cluster: 4096 }, &|_, _| {});
            for (i, r) in owner.into_iter().zip(results) {
                items[i].size += r.bytes;
                items[i].denied |= r.denied && r.bytes == 0;
            }
            for it in items.iter_mut().filter(|i| i.older_than_days.is_some()) {
                let paths: Vec<PathBuf> = it.targets.iter().map(PathBuf::from).collect();
                let r = walk::measure_all(&paths, &Opts { skip: &skip, older: Some(cut), cluster: 4096 }, &|_, _| {});
                it.size = r.iter().map(|m| m.bytes).sum();
            }
            items.retain(|i| i.size > 0 || (i.denied && i.kind == CleanKind::Trash));
            items
        }

        fn clean(&self, items: &[CleanItem]) -> (u64, usize) {
            let (mut freed, mut failures) = (0u64, 0usize);
            for item in items.iter().filter(|i| i.kind != CleanKind::Trash && i.blocked_by.is_none()) {
                for t in &item.targets {
                    let target = Path::new(t);
                    if let Some(days) = item.older_than_days {
                        let cut = SystemTime::now() - Duration::from_secs(days * 86400);
                        remove_older(target, cut, &mut freed, &mut failures);
                        continue;
                    }
                    let victims = if item.contents_only { walk::list(target) } else { vec![target.to_path_buf()] };
                    for v in victims {
                        let size = size_of(&v);
                        match remove_path(&v) {
                            Ok(_) => freed += size,
                            Err(_) => failures += 1,
                        }
                    }
                }
            }
            (freed, failures)
        }

        fn reveal(&self, path: &str) {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{path}\"")).spawn();
        }

        fn recycle(&self, path: &str) -> Result<(), String> {
            use windows::Win32::UI::Shell::{
                FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SHFILEOPSTRUCTW, SHFileOperationW,
            };
            let from: Vec<u16> = path.encode_utf16().chain([0, 0]).collect();
            let mut op = SHFILEOPSTRUCTW {
                wFunc: FO_DELETE,
                pFrom: windows::core::PCWSTR(from.as_ptr()),
                fFlags: (FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_NOERRORUI.0 | FOF_SILENT.0) as u16,
                ..Default::default()
            };
            let r = unsafe { SHFileOperationW(&mut op) };
            if r == 0 && !op.fAnyOperationsAborted.as_bool() { Ok(()) } else { Err(format!("SHFileOperation failed: {r}")) }
        }

        fn home(&self) -> String {
            dirs::home_dir().map(|p| s(&p)).unwrap_or_default()
        }
    }

    pub fn pick_folder() -> Option<String> {
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        };
        use windows::Win32::UI::Shell::{FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let opts = dialog.GetOptions().ok()?;
            dialog.SetOptions(opts | FOS_PICKFOLDERS).ok()?;
            dialog.Show(None).ok()?;
            let item = dialog.GetResult().ok()?;
            let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let path = name.to_string().ok();
            CoTaskMemFree(Some(name.0 as *const _));
            path
        }
    }
}

// ---------- macOS backend ----------

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use sizer::Measured;
    use std::collections::HashMap;
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;
    use std::time::{Duration, SystemTime};

    pub struct Mac;

    pub mod sizer {
        use parking_lot::Mutex;
        use std::ffi::{CString, OsStr};
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::MetadataExt;
        use std::path::{Path, PathBuf};
        use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
        use std::time::Duration;

        #[derive(Default, Clone, Debug)]
        pub struct Measured {
            pub bytes: u64,
            pub children: Vec<(String, u64, bool)>,
            pub denied: bool,
        }

        pub struct Ent {
            pub name: String,
            pub dir: bool,
            pub bytes: u64,
            pub mtime: i64,
            pub dev: i32,
        }

        const VDIR: u32 = 2;
        const BUF: usize = 128 * 1024;

        fn rd<T: Copy + Default>(buf: &[u8], at: usize) -> T {
            if at + std::mem::size_of::<T>() > buf.len() {
                return T::default();
            }
            unsafe { std::ptr::read_unaligned(buf.as_ptr().add(at) as *const T) }
        }

        pub fn read(dir: &Path) -> Result<Vec<Ent>, i32> {
            let c = CString::new(dir.as_os_str().as_bytes()).map_err(|_| libc::EINVAL)?;
            let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
            if fd < 0 {
                return Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(libc::EIO));
            }
            let mut attrs: libc::attrlist = unsafe { std::mem::zeroed() };
            attrs.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
            attrs.commonattr = libc::ATTR_CMN_RETURNED_ATTRS
                | libc::ATTR_CMN_NAME
                | libc::ATTR_CMN_DEVID
                | libc::ATTR_CMN_OBJTYPE
                | libc::ATTR_CMN_MODTIME;
            attrs.fileattr = libc::ATTR_FILE_ALLOCSIZE;
            let mut buf = vec![0u8; BUF];
            let mut out = vec![];
            let mut result = Ok(());
            loop {
                let n = unsafe {
                    libc::getattrlistbulk(
                        fd,
                        &mut attrs as *mut _ as *mut libc::c_void,
                        buf.as_mut_ptr() as *mut libc::c_void,
                        BUF,
                        libc::FSOPT_PACK_INVAL_ATTRS as u64,
                    )
                };
                if n <= 0 {
                    if n < 0 && out.is_empty() {
                        result = Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(libc::EIO));
                    }
                    break;
                }
                let mut at = 0usize;
                for _ in 0..n {
                    let len = rd::<u32>(&buf, at) as usize;
                    if len == 0 || at + len > BUF {
                        break;
                    }
                    let entry = &buf[at..at + len];
                    let name_ref = 24;
                    let name_off = rd::<i32>(entry, name_ref);
                    let name_len = rd::<u32>(entry, name_ref + 4) as usize;
                    let start = (name_ref as i64 + name_off as i64).max(0) as usize;
                    let end = (start + name_len.saturating_sub(1)).min(len);
                    let name = String::from_utf8_lossy(&entry[start.min(end)..end]).into_owned();
                    let dev = rd::<i32>(entry, 32);
                    let kind = rd::<u32>(entry, 36);
                    let mtime = rd::<i64>(entry, 40);
                    let bytes = if kind == VDIR { 0 } else { rd::<i64>(entry, 56).max(0) as u64 };
                    out.push(Ent { name, dir: kind == VDIR, bytes, mtime, dev });
                    at += len;
                }
            }
            unsafe { libc::close(fd) };
            result.map(|_| out)
        }

        fn counted(e: &Ent, older: Option<i64>) -> bool {
            older.is_none_or(|cut| e.mtime <= cut)
        }

        fn denied_errno(e: i32) -> bool {
            e == libc::EPERM || e == libc::EACCES
        }

        struct Slot {
            job: usize,
            name: String,
            is_dir: bool,
            bytes: AtomicU64,
        }

        pub fn measure_all(jobs: &[PathBuf], older: Option<i64>, progress: &(dyn Fn(usize, usize) + Sync)) -> Vec<Measured> {
            let n = jobs.len();
            let mut slots: Vec<Slot> = vec![];
            let mut stack: Vec<(PathBuf, usize)> = vec![];
            let job_left: Vec<AtomicUsize> = (0..n).map(|_| AtomicUsize::new(0)).collect();
            let job_bytes: Vec<AtomicU64> = (0..n).map(|_| AtomicU64::new(0)).collect();
            let denied: Vec<AtomicBool> = (0..n).map(|_| AtomicBool::new(false)).collect();
            let mut devs: Vec<i32> = vec![0; n];
            for (j, p) in jobs.iter().enumerate() {
                let meta = match std::fs::symlink_metadata(p) {
                    Ok(m) => m,
                    Err(e) => {
                        denied[j].store(e.raw_os_error().is_some_and(denied_errno), Relaxed);
                        continue;
                    }
                };
                devs[j] = meta.dev() as i32;
                if !meta.is_dir() {
                    if older.is_none_or(|cut| meta.mtime() <= cut) {
                        job_bytes[j].store(meta.blocks() * 512, Relaxed);
                    }
                    continue;
                }
                let ents = match read(p) {
                    Ok(v) => v,
                    Err(e) => {
                        denied[j].store(denied_errno(e), Relaxed);
                        continue;
                    }
                };
                for e in ents {
                    if e.dir {
                        slots.push(Slot { job: j, name: e.name.clone(), is_dir: true, bytes: AtomicU64::new(0) });
                        if e.dev == devs[j] {
                            stack.push((p.join(OsStr::new(&e.name)), slots.len() - 1));
                            job_left[j].fetch_add(1, Relaxed);
                        }
                    } else {
                        let size = if counted(&e, older) { e.bytes } else { 0 };
                        slots.push(Slot { job: j, name: e.name, is_dir: false, bytes: AtomicU64::new(size) });
                    }
                }
            }
            let done = AtomicUsize::new(job_left.iter().filter(|l| l.load(Relaxed) == 0).count());
            progress(done.load(Relaxed), n);
            let pending = AtomicUsize::new(stack.len());
            let queue = Mutex::new(stack);
            let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(4, 16);
            std::thread::scope(|s| {
                for _ in 0..threads {
                    s.spawn(|| {
                        let mut local: Vec<(PathBuf, usize)> = vec![];
                        loop {
                            let next = queue.lock().pop();
                            let Some((dir, slot)) = next else {
                                if pending.load(Relaxed) == 0 {
                                    break;
                                }
                                std::thread::sleep(Duration::from_millis(1));
                                continue;
                            };
                            let job = slots[slot].job;
                            match read(&dir) {
                                Ok(ents) => {
                                    let mut sum = 0u64;
                                    for e in ents {
                                        if e.dir {
                                            if e.dev == devs[job] {
                                                local.push((dir.join(OsStr::new(&e.name)), slot));
                                            }
                                        } else if counted(&e, older) {
                                            sum += e.bytes;
                                        }
                                    }
                                    slots[slot].bytes.fetch_add(sum, Relaxed);
                                    if !local.is_empty() {
                                        pending.fetch_add(local.len(), Relaxed);
                                        job_left[job].fetch_add(local.len(), Relaxed);
                                        queue.lock().append(&mut local);
                                    }
                                }
                                Err(e) => {
                                    if denied_errno(e) {
                                        denied[job].store(true, Relaxed);
                                    }
                                }
                            }
                            if job_left[job].fetch_sub(1, Relaxed) == 1 {
                                let d = done.fetch_add(1, Relaxed) + 1;
                                progress(d, n);
                            }
                            pending.fetch_sub(1, Relaxed);
                        }
                    });
                }
            });
            let mut out: Vec<Measured> =
                (0..n).map(|j| Measured { bytes: job_bytes[j].load(Relaxed), children: vec![], denied: denied[j].load(Relaxed) }).collect();
            for s in slots {
                let b = s.bytes.into_inner();
                let m = &mut out[s.job];
                m.bytes += b;
                if b > 0 {
                    m.children.push((s.name, b, s.is_dir));
                }
            }
            out
        }
    }

    fn is_real_dir(p: &Path) -> bool {
        std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
    }

    fn cutoff(days: u64) -> i64 {
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        now - (days * 86400) as i64
    }

    fn s(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    fn name_of(p: &Path) -> String {
        p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| s(p))
    }

    fn home_dir() -> PathBuf {
        dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
    }

    pub fn children(p: &Path) -> Vec<PathBuf> {
        let Ok(rd) = std::fs::read_dir(p) else { return vec![] };
        let mut v: Vec<PathBuf> = rd.flatten().filter(|e| e.file_name() != ".DS_Store").map(|e| e.path()).collect();
        v.sort();
        v
    }

    fn exists(p: &Path) -> bool {
        std::fs::symlink_metadata(p).is_ok()
    }

    fn display_name(p: &Path) -> String {
        let n = name_of(p);
        n.strip_suffix(".app").filter(|s| !s.is_empty()).map(str::to_string).unwrap_or(n)
    }

    fn bundle_id(bundle: &Path) -> Option<String> {
        let d = crate::data::macos::info_plist(&s(bundle))?;
        d.get("CFBundleIdentifier").and_then(|v| v.as_string()).map(str::to_lowercase)
    }

    fn app_names() -> &'static HashMap<String, String> {
        static APPS: OnceLock<HashMap<String, String>> = OnceLock::new();
        APPS.get_or_init(|| {
            let mut map = HashMap::new();
            let roots = [
                PathBuf::from("/Applications"),
                PathBuf::from("/System/Applications"),
                home_dir().join("Applications"),
                PathBuf::from("/System/Library/CoreServices"),
            ];
            let mut stack: Vec<(PathBuf, usize)> = roots.into_iter().map(|r| (r, 0)).collect();
            while let Some((dir, depth)) = stack.pop() {
                for p in children(&dir) {
                    if p.extension().is_some_and(|e| e == "app") {
                        if let Some(id) = bundle_id(&p) {
                            map.entry(id).or_insert_with(|| display_name(&p));
                        }
                    } else if depth == 0 && is_real_dir(&p) {
                        stack.push((p, 1));
                    }
                }
            }
            map
        })
    }

    pub fn pretty(folder: &str) -> String {
        if folder.contains('.')
            && let Some(name) = app_names().get(&folder.to_lowercase())
        {
            return name.clone();
        }
        folder.strip_prefix("com.apple.").map(str::to_string).unwrap_or_else(|| folder.to_string())
    }

    struct Source {
        category: &'static str,
        kind: Kind,
        hint: Hint,
        paths: Vec<PathBuf>,
    }

    const STANDARD: [&str; 9] = ["Applications", "Desktop", "Documents", "Downloads", "Library", "Movies", "Music", "Pictures", "Public"];

    const TOOLCHAINS: [&str; 26] = [
        "go",
        ".npm",
        ".cargo",
        ".rustup",
        ".gradle",
        ".m2",
        ".pyenv",
        ".nvm",
        ".bun",
        ".cache",
        ".local",
        ".android",
        ".cocoapods",
        ".gem",
        ".expo",
        ".vscode",
        ".cursor",
        ".docker",
        ".deno",
        ".dotnet",
        ".swiftpm",
        ".rbenv",
        ".sdkman",
        ".konan",
        ".pub-cache",
        ".flutter",
    ];

    const CHAT_WORDS: [&str; 15] = [
        "messages",
        "wechat",
        "xinwechat",
        "telegram",
        "whatsapp",
        "zalo",
        "discord",
        "slack",
        "signal",
        "teams",
        "messenger",
        "line",
        "viber",
        "skype",
        "facebook",
    ];

    const LIBRARY_COVERED: [&str; 7] =
        ["Application Support", "Containers", "Group Containers", "Caches", "Developer", "Messages", "Mobile Documents"];

    fn progress_report(progress: &(dyn Fn(f32, String) + Sync)) -> impl Fn(usize, usize) + Sync + '_ {
        move |d: usize, n: usize| progress(d as f32 / n.max(1) as f32, format!("Measured {d} of {n} places"))
    }

    fn system_tree(target: &Target, progress: &(dyn Fn(f32, String) + Sync)) -> Node {
        let Target::Volume { title, total, free, .. } = target else { unreachable!() };
        let home = home_dir();
        let h = |rel: &str| home.join(rel);

        let mut projects = vec![];
        let mut toolchains = vec![];
        let mut hidden = vec![];
        for p in children(&home) {
            if !is_real_dir(&p) {
                continue;
            }
            let name = name_of(&p);
            if STANDARD.contains(&name.as_str()) || name == ".Trash" {
                continue;
            }
            if TOOLCHAINS.contains(&name.as_str()) {
                toolchains.push(p);
            } else if name.starts_with('.') {
                hidden.push(p);
            } else {
                projects.push(p);
            }
        }
        for extra in [PathBuf::from("/opt/homebrew"), h("Library/Android")] {
            if exists(&extra) {
                toolchains.push(extra);
            }
        }

        let mut chats = vec![h("Library/Messages")];
        let mut app_data = vec![];
        for base in ["Library/Application Support", "Library/Containers", "Library/Group Containers"] {
            for p in children(&h(base)) {
                let lower = name_of(&p).to_lowercase();
                if CHAT_WORDS.iter().any(|w| lower.contains(w)) { chats.push(p) } else { app_data.push(p) }
            }
        }
        let other_library: Vec<PathBuf> =
            children(&h("Library")).into_iter().filter(|p| !LIBRARY_COVERED.contains(&name_of(p).as_str())).collect();
        let apps: Vec<PathBuf> = children(Path::new("/Applications")).into_iter().chain(children(&h("Applications"))).collect();

        let sources = [
            Source { category: "Projects and code", kind: Kind::User, hint: Hint::None, paths: projects },
            Source {
                category: "Documents and downloads",
                kind: Kind::User,
                hint: Hint::Review,
                paths: vec![h("Documents"), h("Downloads"), h("Desktop")],
            },
            Source {
                category: "Photos and media",
                kind: Kind::User,
                hint: Hint::None,
                paths: vec![h("Pictures"), h("Movies"), h("Music")],
            },
            Source { category: "iCloud Drive files", kind: Kind::User, hint: Hint::None, paths: children(&h("Library/Mobile Documents")) },
            Source { category: "Chats", kind: Kind::User, hint: Hint::None, paths: chats },
            Source { category: "App caches", kind: Kind::Caches, hint: Hint::Safe, paths: children(&h("Library/Caches")) },
            Source { category: "App data", kind: Kind::AppData, hint: Hint::None, paths: app_data },
            Source {
                category: "Xcode and iOS development",
                kind: Kind::Developer,
                hint: Hint::Partial,
                paths: children(&h("Library/Developer")),
            },
            Source { category: "Developer toolchains", kind: Kind::Developer, hint: Hint::Partial, paths: toolchains },
            Source { category: "Hidden folders", kind: Kind::AppData, hint: Hint::None, paths: hidden },
            Source { category: "Other library", kind: Kind::AppData, hint: Hint::None, paths: other_library },
            Source { category: "Apps", kind: Kind::Apps, hint: Hint::None, paths: apps },
            Source { category: "Trash", kind: Kind::Trash, hint: Hint::Review, paths: vec![h(".Trash")] },
        ];

        let mut jobs: Vec<(isize, PathBuf)> = vec![];
        let mut seen: HashSet<PathBuf> = HashSet::new();
        for (i, src) in sources.iter().enumerate() {
            for p in &src.paths {
                if exists(p) && seen.insert(p.clone()) {
                    jobs.push((i as isize, p.clone()));
                }
            }
        }
        let system_library = PathBuf::from("/Library");
        jobs.push((-1, system_library.clone()));
        let paths: Vec<PathBuf> = jobs.iter().map(|j| j.1.clone()).collect();
        let results = sizer::measure_all(&paths, None, &progress_report(progress));

        let downloads = h("Downloads");
        let mut grouped: Vec<Vec<Node>> = vec![vec![]; sources.len()];
        let mut sys_kids: Vec<Node> = vec![];
        for ((src, path), r) in jobs.iter().zip(results) {
            let Measured { bytes, children, .. } = r;
            if *src < 0 {
                if bytes > 0 {
                    sys_kids.push(source_node(
                        &s(path),
                        "System Library".into(),
                        bytes,
                        true,
                        vec![],
                        Kind::System,
                        Hint::None,
                        "System and others",
                    ));
                }
                continue;
            }
            if bytes == 0 {
                continue;
            }
            let sc = &sources[*src as usize];
            let raw = name_of(path);
            let name = match sc.category {
                "App data" | "App caches" | "Chats" => pretty(&raw),
                "iCloud Drive files" => raw.replace("com~apple~", "").replace('~', "."),
                _ => display_name(path),
            };
            let hint = if *path == downloads {
                Hint::Review
            } else if sc.category == "Documents and downloads" {
                Hint::None
            } else {
                sc.hint
            };
            let is_dir = is_real_dir(path);
            grouped[*src as usize].push(source_node(&s(path), name, bytes, is_dir, children, sc.kind, hint, sc.category));
        }
        let mut categories = vec![];
        for (i, kids) in grouped.into_iter().enumerate() {
            if kids.is_empty() {
                continue;
            }
            let sc = &sources[i];
            let size = kids.iter().map(|k| k.size).sum();
            let mut cat = Node::new(format!("cat:{}", sc.category), sc.category, None, size, sc.kind, sc.hint, sc.category);
            cat.children = kids;
            cat.children.sort_by_key(|n| std::cmp::Reverse(n.size));
            categories.push(cat);
        }
        let name = if title.is_empty() || title == "/" { "Macintosh HD".to_string() } else { title.clone() };
        finish_tree(name, *total, *free, categories, sys_kids, "macOS, snapshots and unreadable", true)
    }

    fn generic_tree(target: &Target, progress: &(dyn Fn(f32, String) + Sync)) -> Node {
        let (root, title, total, free) = match target {
            Target::Volume { mount, title, total, free, .. } => (PathBuf::from(mount), title.clone(), *total, *free),
            Target::Folder(p) => (PathBuf::from(p), name_of(Path::new(p)), 0, 0),
        };
        let paths = children(&root);
        let results = sizer::measure_all(&paths, None, &progress_report(progress));
        let mut kids = vec![];
        for (p, r) in paths.iter().zip(results) {
            if r.bytes == 0 {
                continue;
            }
            let name = display_name(p);
            let (kind, hint) = if name == ".Trashes" { (Kind::Trash, Hint::Review) } else { generic_kind(&name) };
            kids.push(source_node(&s(p), name, r.bytes, is_real_dir(p), r.children, kind, hint, &title));
        }
        finish_tree(title, total, free, kids, vec![], "Unreadable", false)
    }

    fn running_bundle_ids() -> HashSet<String> {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
        let Ok(mut sys) = System::new() else { return HashSet::new() };
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_exe(UpdateKind::Always));
        let bundles: HashSet<String> = sys
            .processes()
            .values()
            .filter_map(|p| p.exe().map(|e| e.to_string_lossy().into_owned()))
            .filter_map(|e| crate::data::macos::bundle_path(&e).map(str::to_string))
            .collect();
        bundles.iter().filter_map(|b| bundle_id(Path::new(b))).collect()
    }

    fn candidates() -> Vec<CleanItem> {
        let home = home_dir();
        let p = |rel: &str| home.join(rel);
        let mut out: Vec<CleanItem> = vec![];
        let mut add = |kind: CleanKind, name: &str, paths: Vec<PathBuf>, contents: bool, older: Option<u64>| {
            let existing: Vec<String> = paths.iter().filter(|p| p.exists()).map(|p| s(p)).collect();
            if !existing.is_empty() {
                out.push(CleanItem::new(kind, name, existing, contents, older));
            }
        };
        let package: [(&str, Vec<PathBuf>); 16] = [
            ("npm", vec![p(".npm/_cacache")]),
            ("pnpm", vec![p("Library/pnpm/store"), p("Library/Caches/pnpm")]),
            ("Yarn", vec![p("Library/Caches/Yarn")]),
            ("Bun", vec![p(".bun/install/cache"), p("Library/Caches/bun")]),
            ("pip", vec![p("Library/Caches/pip")]),
            ("uv", vec![p(".cache/uv")]),
            ("Homebrew", vec![p("Library/Caches/Homebrew")]),
            ("Cargo", vec![p(".cargo/registry/cache"), p(".cargo/git/db")]),
            ("Go build", vec![p("Library/Caches/go-build")]),
            ("Gradle", vec![p(".gradle/caches")]),
            ("CocoaPods", vec![p("Library/Caches/CocoaPods")]),
            ("Swift Package Manager", vec![p("Library/Caches/org.swift.swiftpm")]),
            ("Deno", vec![p("Library/Caches/deno")]),
            ("Playwright", vec![p("Library/Caches/ms-playwright")]),
            ("node-gyp", vec![p("Library/Caches/node-gyp")]),
            ("TypeScript", vec![p("Library/Caches/typescript")]),
        ];
        let mut claimed: HashSet<PathBuf> = HashSet::new();
        for (name, paths) in package {
            claimed.extend(paths.iter().cloned());
            add(CleanKind::PackageCaches, name, paths, true, None);
        }
        for path in children(&p("Library/Caches")) {
            if !claimed.contains(&path) && path.is_dir() {
                add(CleanKind::Caches, &pretty(&name_of(&path)), vec![path], true, None);
            }
        }
        add(CleanKind::Developer, "Xcode DerivedData", vec![p("Library/Developer/Xcode/DerivedData")], true, None);
        add(
            CleanKind::Developer,
            "Xcode Device Support",
            vec![
                p("Library/Developer/Xcode/iOS DeviceSupport"),
                p("Library/Developer/Xcode/watchOS DeviceSupport"),
                p("Library/Developer/Xcode/tvOS DeviceSupport"),
            ],
            true,
            None,
        );
        add(CleanKind::Developer, "Xcode Previews", vec![p("Library/Developer/Xcode/UserData/Previews")], true, None);
        add(CleanKind::Developer, "Simulator Caches", vec![p("Library/Developer/CoreSimulator/Caches")], true, None);
        add(CleanKind::Developer, "Xcode Archives Products", vec![p("Library/Developer/Xcode/Products")], true, None);
        for path in children(&p("Library/Logs")) {
            let dir = path.is_dir();
            add(CleanKind::Logs, &pretty(&name_of(&path)), vec![path], dir, None);
        }
        add(CleanKind::Temporary, "Temporary files", vec![std::env::temp_dir()], true, Some(3));
        for path in children(&p("Downloads")) {
            let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if ["dmg", "pkg", "mpkg", "iso", "xip"].contains(&ext.as_str()) {
                add(CleanKind::Installers, &name_of(&path), vec![path], false, None);
            }
        }
        for path in children(&p(".claude/projects")) {
            if path.is_dir() {
                let flat = name_of(&path).replace('-', "/");
                let last = flat.rsplit('/').find(|x| !x.is_empty()).unwrap_or(&flat).to_string();
                add(CleanKind::AgentSessions, &format!("Claude Code: {last}"), vec![path], true, Some(30));
            }
        }
        add(CleanKind::AgentSessions, "Codex sessions", vec![p(".codex/sessions")], true, Some(30));
        add(CleanKind::AgentSessions, "Codex archived sessions", vec![p(".codex/archived_sessions")], true, Some(30));
        add(CleanKind::Trash, "Trash", vec![p(".Trash")], true, None);
        out
    }

    fn measure(path: &Path) -> Measured {
        sizer::measure_all(&[path.to_path_buf()], None, &|_, _| {}).remove(0)
    }

    fn remove_path(p: &Path) -> std::io::Result<()> {
        let m = std::fs::symlink_metadata(p)?;
        if m.is_dir() && !m.file_type().is_symlink() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) }
    }

    fn remove_older(dir: &Path, cut: SystemTime, freed: &mut u64, failures: &mut usize) {
        for p in children(dir) {
            let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
            if m.is_dir() {
                remove_older(&p, cut, freed, failures);
            } else if m.modified().is_ok_and(|t| t < cut) {
                let size = m.blocks() * 512;
                match std::fs::remove_file(&p) {
                    Ok(_) => *freed += size,
                    Err(_) => *failures += 1,
                }
            }
        }
    }

    impl Backend for Mac {
        fn build(&self, target: &Target, progress: &(dyn Fn(f32, String) + Sync)) -> Node {
            match target {
                Target::Volume { system: true, .. } => system_tree(target, progress),
                _ => generic_tree(target, progress),
            }
        }

        fn children(&self, node: &Node) -> Vec<Node> {
            let Some(path) = node.path.clone() else { return vec![] };
            measure(Path::new(&path))
                .children
                .into_iter()
                .filter(|c| c.1 > 0)
                .map(|(name, size, is_dir)| {
                    let p = join(&path, &name);
                    let mut n = Node::new(p.clone(), name, Some(p), size, node.kind, node.hint, &node.category);
                    n.loaded = false;
                    n.is_dir = is_dir;
                    n
                })
                .collect()
        }

        fn clean_candidates(&self) -> Vec<CleanItem> {
            let mut items = candidates();
            let mut groups: Vec<Option<u64>> = items.iter().map(|i| i.older_than_days).collect();
            groups.sort();
            groups.dedup();
            for days in groups {
                let older = days.map(cutoff);
                let mut paths: Vec<PathBuf> = vec![];
                let mut owner: Vec<usize> = vec![];
                for (i, it) in items.iter().enumerate().filter(|(_, it)| it.older_than_days == days) {
                    for t in &it.targets {
                        paths.push(PathBuf::from(t));
                        owner.push(i);
                    }
                }
                let results = sizer::measure_all(&paths, older, &|_, _| {});
                let mut denied: HashSet<usize> = HashSet::new();
                for (i, r) in owner.into_iter().zip(results) {
                    items[i].size += r.bytes;
                    if r.denied {
                        denied.insert(i);
                    }
                }
                for i in denied {
                    items[i].denied = items[i].size == 0;
                }
            }
            items.retain(|i| i.size > 0 || (i.denied && i.kind == CleanKind::Trash));
            let running = running_bundle_ids();
            for item in items.iter_mut().filter(|i| i.kind == CleanKind::Caches) {
                let folder = item.targets.first().map(|t| name_of(Path::new(t)).to_lowercase()).unwrap_or_default();
                if running.contains(&folder) {
                    item.blocked_by = Some(item.name.clone());
                }
            }
            items
        }

        fn clean(&self, items: &[CleanItem]) -> (u64, usize) {
            let (mut freed, mut failures) = (0u64, 0usize);
            for item in items.iter().filter(|i| i.blocked_by.is_none()) {
                for t in &item.targets {
                    let target = Path::new(t);
                    if let Some(days) = item.older_than_days {
                        let cut = SystemTime::now() - Duration::from_secs(days * 86400);
                        remove_older(target, cut, &mut freed, &mut failures);
                        continue;
                    }
                    let victims = if item.contents_only { children(target) } else { vec![target.to_path_buf()] };
                    for v in victims {
                        let size = measure(&v).bytes;
                        match remove_path(&v) {
                            Ok(_) => freed += size,
                            Err(_) => failures += 1,
                        }
                    }
                }
            }
            (freed, failures)
        }

        fn reveal(&self, path: &str) {
            crate::data::reveal_in_files(path);
        }

        fn recycle(&self, path: &str) -> Result<(), String> {
            use objc2_foundation::{NSFileManager, NSString, NSURL};
            let url = NSURL::fileURLWithPath(&NSString::from_str(path));
            NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, None).map_err(|e| e.to_string())
        }

        fn home(&self) -> String {
            s(&home_dir())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voronoi_areas_match_weights() {
        let rect = vec![P::new(0.0, 0.0), P::new(800.0, 0.0), P::new(800.0, 600.0), P::new(0.0, 600.0)];
        let weights = [40.0, 20.0, 10.0, 10.0, 5.0, 5.0, 4.0, 3.0, 2.0, 1.0];
        let cells = voronoi::layout(&weights, &rect, 160, 7);
        let total: f64 = weights.iter().sum();
        for (w, c) in weights.iter().zip(&cells) {
            let share = geo::area(c) / (800.0 * 600.0);
            assert!((share - w / total).abs() < 0.03, "{share} vs {}", w / total);
        }
    }

    #[test]
    fn walker_measures_children() {
        let dir = std::env::temp_dir().join(format!("komtr-walk-{}", std::process::id()));
        let _ = std::fs::create_dir_all(dir.join("a/b"));
        std::fs::write(dir.join("a/b/x.bin"), vec![1u8; 20000]).unwrap();
        std::fs::write(dir.join("y.bin"), vec![1u8; 5000]).unwrap();
        let skip = HashSet::new();
        let r = walk::measure_all(std::slice::from_ref(&dir), &walk::Opts { skip: &skip, older: None, cluster: 4096 }, &|_, _| {});
        assert!(r[0].bytes >= 25000);
        assert_eq!(r[0].children.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_sizer_matches_blocks() {
        use std::os::unix::fs::MetadataExt;
        let dir = std::env::temp_dir().join(format!("komtr-sizer-{}", std::process::id()));
        let _ = std::fs::create_dir_all(dir.join("a/b"));
        std::fs::write(dir.join("a/b/x.bin"), vec![1u8; 20000]).unwrap();
        std::fs::write(dir.join("y.bin"), vec![1u8; 5000]).unwrap();
        let blocks = |p: &str| std::fs::symlink_metadata(dir.join(p)).unwrap().blocks() * 512;
        let r = mac::sizer::measure_all(std::slice::from_ref(&dir), None, &|_, _| {});
        assert_eq!(r[0].bytes, blocks("a/b/x.bin") + blocks("y.bin"));
        assert_eq!(r[0].children.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
