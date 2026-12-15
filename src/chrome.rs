use crate::theme::{Theme, alpha, hex};
use egui::epaint::{Mesh, PathShape, Vertex, WHITE_UV};
use egui::viewport::ResizeDirection;
use egui::{Color32, CursorIcon, Id, Painter, Pos2, Rect, Response, Sense, Shadow, Stroke, Ui, Vec2, ViewportCommand, pos2, vec2};

pub const MARGIN: f32 = 14.0;
pub const CORNER: f32 = 24.0;
pub const LIGHT: f32 = 30.0;

#[derive(Clone, Copy)]
pub struct Geometry {
    pub margin: f32,
    pub corner: f32,
    pub resizable: bool,
}

pub fn geometry(ctx: &egui::Context) -> Geometry {
    let (full, max) = ctx.input(|i| (i.viewport().fullscreen.unwrap_or(false), i.viewport().maximized.unwrap_or(false)));
    if full {
        Geometry { margin: 0.0, corner: 0.0, resizable: false }
    } else if max {
        Geometry { margin: 4.0, corner: CORNER, resizable: false }
    } else {
        Geometry { margin: MARGIN, corner: CORNER, resizable: true }
    }
}

pub fn paint_backdrop(p: &Painter, t: &Theme, card: Rect, corner: f32, sidebar: Option<f32>) {
    if corner > 0.0 {
        let shadow = Shadow { offset: [0, 4], blur: 14, spread: 0, color: alpha(Color32::BLACK, if t.dark { 0.45 } else { 0.16 }) };
        p.add(shadow.as_shape(card, corner));
        p.rect_filled(card.shrink(1.0), corner - 1.0, t.canvas);
    }
    let cr = corner as u8;
    let Some(w) = sidebar else {
        p.rect_filled(card, corner, t.canvas);
        return;
    };
    let split = card.left() + w;
    p.rect_filled(Rect::from_min_max(card.min, pos2(split, card.bottom())), egui::CornerRadius { nw: cr, sw: cr, ne: 0, se: 0 }, t.sidebar);
    p.rect_filled(Rect::from_min_max(pos2(split, card.top()), card.max), egui::CornerRadius { nw: 0, sw: 0, ne: cr, se: cr }, t.canvas);
}

pub fn paint_border(p: &Painter, t: &Theme, card: Rect, corner: f32) {
    if corner > 0.0 {
        p.rect_stroke(card, corner, Stroke::new(1.0, alpha(t.line, 0.7)), egui::StrokeKind::Inside);
    }
}

pub fn toggle_zoom(ctx: &egui::Context, full_screen: bool) {
    let (full, max) = ctx.input(|i| (i.viewport().fullscreen.unwrap_or(false), i.viewport().maximized.unwrap_or(false)));
    if full_screen || full {
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!full));
    } else {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!max));
    }
}

pub fn drag_area(ui: &mut Ui, rect: Rect, id: &str) {
    let resp = ui.interact(rect, Id::unique(("drag", id)), Sense::click_and_drag());
    if resp.double_clicked() {
        toggle_zoom(ui.ctx(), false);
    } else if resp.drag_started() {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

struct Palette {
    top: u32,
    bottom: u32,
    rim: u32,
    glyph: u32,
}

const YELLOW: Palette = Palette { top: 0xFFC84F, bottom: 0xF4A52A, rim: 0xDB911C, glyph: 0x8F5C0E };
const GREEN: Palette = Palette { top: 0x4BC768, bottom: 0x2FA54F, rim: 0x248E43, glyph: 0x175A2C };
const RED: Palette = Palette { top: 0xFF6461, bottom: 0xE84444, rim: 0xC93535, glyph: 0x7C1717 };
const IDLE: Palette = Palette { top: 0xD9D9DD, bottom: 0xC6C6CB, rim: 0xB4B4BA, glyph: 0x8A8A90 };

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Minimize,
    Close,
    Zoom,
}

fn shade(pal: &Palette, y: f32, top: f32, bottom: f32) -> Color32 {
    let f = ((y - top) / (bottom - top).max(1.0)).clamp(0.0, 1.0);
    let base = hex(pal.top).lerp_to_gamma(hex(pal.bottom), f);
    let gloss = (1.0 - f * 2.0).max(0.0) * 0.14;
    base.lerp_to_gamma(Color32::WHITE, gloss)
}

fn fill_gradient(p: &Painter, outline: &[Pos2], center: Pos2, pal: &Palette) {
    let (top, bottom) = outline.iter().fold((f32::MAX, f32::MIN), |(a, b), q| (a.min(q.y), b.max(q.y)));
    let mut mesh = Mesh::default();
    mesh.vertices.push(Vertex { pos: center, uv: WHITE_UV, color: shade(pal, center.y, top, bottom) });
    for q in outline {
        mesh.vertices.push(Vertex { pos: *q, uv: WHITE_UV, color: shade(pal, q.y, top, bottom) });
    }
    let n = outline.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(mesh);
}

fn circle_outline(c: Pos2, r: f32) -> Vec<Pos2> {
    (0..64).map(|i| c + Vec2::angled(i as f32 / 64.0 * std::f32::consts::TAU) * r).collect()
}

fn glossy_circle(p: &Painter, c: Pos2, r: f32, pal: &Palette) {
    p.circle_filled(c + vec2(0.0, 1.5), r + 1.0, alpha(Color32::BLACK, 0.07));
    p.circle_filled(c + vec2(0.0, 1.5), r, alpha(Color32::BLACK, 0.13));
    fill_gradient(p, &circle_outline(c, r), c, pal);
    p.circle_stroke(c, r - 0.5, Stroke::new(1.0, hex(pal.rim)));
}

struct Bean {
    center: Pos2,
    radius: f32,
    thickness: f32,
    from: f32,
    to: f32,
}

impl Bean {
    fn spine(&self) -> Vec<(Pos2, Vec2)> {
        (0..=40)
            .map(|i| {
                let k = i as f32 / 40.0;
                let a = (self.from + (self.to - self.from) * k).to_radians();
                let swell = 1.0 + 0.08 * (k * std::f32::consts::PI).sin();
                let dir = Vec2::angled(a);
                (self.center + dir * self.radius * swell, dir)
            })
            .collect()
    }

    fn outline(&self, scale: f32, anchor: Pos2) -> Vec<Pos2> {
        let h = self.thickness / 2.0;
        let spine = self.spine();
        let mut pts: Vec<Pos2> = spine.iter().map(|(q, d)| *q + *d * h).collect();
        let (end, end_dir) = *spine.last().unwrap();
        let end_a = end_dir.angle();
        for i in 1..12 {
            let a = end_a + std::f32::consts::PI * i as f32 / 12.0;
            pts.push(end + Vec2::angled(a) * h);
        }
        pts.extend(spine.iter().rev().map(|(q, d)| *q - *d * h));
        let (start, start_dir) = spine[0];
        let start_a = start_dir.angle() + std::f32::consts::PI;
        for i in 1..12 {
            let a = start_a + std::f32::consts::PI * i as f32 / 12.0;
            pts.push(start + Vec2::angled(a) * h);
        }
        pts.into_iter().map(|q| anchor + (q - anchor) * scale).collect()
    }

    fn contains(&self, q: Pos2) -> bool {
        let v = q - self.center;
        let mut deg = v.angle().to_degrees();
        if deg < 0.0 {
            deg += 360.0;
        }
        let pad = 6.0;
        if deg < self.from - pad || deg > self.to + pad {
            return false;
        }
        let k = ((deg - self.from) / (self.to - self.from)).clamp(0.0, 1.0);
        let r = self.radius * (1.0 + 0.08 * (k * std::f32::consts::PI).sin());
        (v.length() - r).abs() <= self.thickness / 2.0 + 1.0
    }
}

fn round_line(p: &Painter, a: Pos2, b: Pos2, width: f32, color: Color32) {
    p.line_segment([a, b], Stroke::new(width, color));
    p.circle_filled(a, width / 2.0, color);
    p.circle_filled(b, width / 2.0, color);
}

pub fn traffic_lights(ui: &mut Ui, card_min: Pos2, active: bool) {
    let ctx = ui.ctx().clone();
    let d = LIGHT;
    let o = d * 0.36;
    let origin = card_min + vec2(6.0 - o, 6.0 - o);
    let close_c = origin + vec2(o + d * 0.86, o + d * 0.85);
    let zoom_d = d * 0.5;
    let zoom_c = close_c + vec2(d * 0.92, 0.0);
    let bean = Bean { center: close_c, radius: d * 0.94, thickness: d * 0.36, from: 197.0, to: 253.0 };
    let frame = Rect::from_min_max(origin, pos2(zoom_c.x + zoom_d, origin.y + o + d * 2.0));

    let resp = ui.interact(frame, Id::unique("traffic-lights"), Sense::click());
    let pointer = ctx.pointer_latest_pos();
    let part_at = |q: Pos2| {
        if q.distance(close_c) <= d / 2.0 {
            Some(Part::Close)
        } else if q.distance(zoom_c) <= zoom_d / 2.0 + 1.0 {
            Some(Part::Zoom)
        } else if bean.contains(q) {
            Some(Part::Minimize)
        } else {
            None
        }
    };
    let hovered = if resp.hovered() { pointer.and_then(part_at) } else { None };
    let down = ctx.input(|i| i.pointer.primary_down());

    let scale = |part: Part| {
        let target = if hovered == Some(part) { if down && resp.is_pointer_button_down_on() { 0.9 } else { 1.06 } } else { 1.0 };
        ctx.animate_value_with_time(Id::unique(("light-scale", part as u8)), target, 0.12)
    };

    let p = ui.painter().clone();
    let (yellow, red, green) = if active { (&YELLOW, &RED, &GREEN) } else { (&IDLE, &IDLE, &IDLE) };

    let s = scale(Part::Minimize);
    let anchor = frame.left_top() + Vec2::splat((o + d * 2.0) / 2.0);
    let outline = bean.outline(s, anchor);
    let shadow: Vec<Pos2> = outline.iter().map(|q| *q + vec2(0.0, 1.5)).collect();
    p.add(PathShape::closed_line(shadow, Stroke::new(2.0, alpha(Color32::BLACK, 0.10))));
    fill_bean(&p, &bean, s, anchor, yellow);
    p.add(PathShape::closed_line(outline, Stroke::new(1.0, hex(yellow.rim))));
    let mid = 225f32.to_radians();
    let mp = anchor + (close_c + Vec2::angled(mid) * d * 0.94 * 1.08 - anchor) * s;
    let dir = Vec2::angled((-22f32).to_radians());
    let half = (d * 0.34 - d * 0.1) / 2.0 * s;
    round_line(&p, mp - dir * half, mp + dir * half, d * 0.1 * s, hex(yellow.glyph));

    let s = scale(Part::Close);
    glossy_circle(&p, close_c, d / 2.0 * s, red);
    let k = d * 0.3 * s / 2.0;
    let w = (d * 0.3 * 0.26).max(1.6) * s;
    round_line(&p, close_c + vec2(-k, -k), close_c + vec2(k, k), w, hex(red.glyph));
    round_line(&p, close_c + vec2(k, -k), close_c + vec2(-k, k), w, hex(red.glyph));

    let s = scale(Part::Zoom);
    glossy_circle(&p, zoom_c, zoom_d / 2.0 * s, green);
    let g = zoom_d * 0.44 * s;
    let gap = (g * 0.16).max(1.0);
    let tl = zoom_c - Vec2::splat(g / 2.0);
    let c = hex(green.glyph);
    p.add(egui::Shape::convex_polygon(vec![tl, tl + vec2(g - gap, 0.0), tl + vec2(0.0, g - gap)], c, Stroke::NONE));
    p.add(egui::Shape::convex_polygon(vec![tl + vec2(g, g), tl + vec2(gap, g), tl + vec2(g, gap)], c, Stroke::NONE));

    let resp = match hovered {
        Some(Part::Close) => resp.on_hover_text("Close"),
        Some(Part::Minimize) => resp.on_hover_text("Minimize"),
        Some(Part::Zoom) => resp.on_hover_text("Zoom (Alt for full screen)"),
        None => resp,
    };
    if hovered.is_some() {
        ctx.set_cursor_icon(CursorIcon::Default);
    }
    if resp.clicked() {
        match resp.interact_pointer_pos().and_then(part_at) {
            Some(Part::Close) => ctx.send_viewport_cmd(ViewportCommand::Close),
            Some(Part::Minimize) => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
            Some(Part::Zoom) => toggle_zoom(&ctx, ctx.input(|i| i.modifiers.alt)),
            None => {}
        }
    }
}

fn fill_bean(p: &Painter, bean: &Bean, scale: f32, anchor: Pos2, pal: &Palette) {
    let h = bean.thickness / 2.0;
    let spine = bean.spine();
    let map = |q: Pos2| anchor + (q - anchor) * scale;
    let all: Vec<Pos2> = bean.outline(scale, anchor);
    let (top, bottom) = all.iter().fold((f32::MAX, f32::MIN), |(a, b), q| (a.min(q.y), b.max(q.y)));
    let mut mesh = Mesh::default();
    let vtx = |mesh: &mut Mesh, q: Pos2| {
        mesh.vertices.push(Vertex { pos: q, uv: WHITE_UV, color: shade(pal, q.y, top, bottom) });
        mesh.vertices.len() as u32 - 1
    };
    let mut prev: Option<(u32, u32)> = None;
    for (q, d) in &spine {
        let a = vtx(&mut mesh, map(*q + *d * h));
        let b = vtx(&mut mesh, map(*q - *d * h));
        if let Some((pa, pb)) = prev {
            mesh.add_triangle(pa, pb, a);
            mesh.add_triangle(pb, b, a);
        }
        prev = Some((a, b));
    }
    for (c, dir, flip) in [(spine[0].0, spine[0].1, true), (spine[spine.len() - 1].0, spine[spine.len() - 1].1, false)] {
        let center = vtx(&mut mesh, map(c));
        let base = dir.angle() + if flip { std::f32::consts::PI } else { 0.0 };
        let ids: Vec<u32> =
            (0..=12).map(|i| vtx(&mut mesh, map(c + Vec2::angled(base + std::f32::consts::PI * i as f32 / 12.0) * h))).collect();
        for w in ids.windows(2) {
            mesh.add_triangle(center, w[0], w[1]);
        }
    }
    p.add(mesh);
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct Edge {
    left: bool,
    right: bool,
    top: bool,
    bottom: bool,
}

impl Edge {
    fn any(self) -> bool {
        self.left || self.right || self.top || self.bottom
    }

    fn direction(self) -> ResizeDirection {
        match (self.left, self.right, self.top, self.bottom) {
            (true, _, true, _) => ResizeDirection::NorthWest,
            (true, _, _, true) => ResizeDirection::SouthWest,
            (_, true, true, _) => ResizeDirection::NorthEast,
            (_, true, _, true) => ResizeDirection::SouthEast,
            (true, _, _, _) => ResizeDirection::West,
            (_, true, _, _) => ResizeDirection::East,
            (_, _, true, _) => ResizeDirection::North,
            _ => ResizeDirection::South,
        }
    }

    fn cursor(self) -> CursorIcon {
        match self.direction() {
            ResizeDirection::NorthWest => CursorIcon::ResizeNorthWest,
            ResizeDirection::SouthWest => CursorIcon::ResizeSouthWest,
            ResizeDirection::NorthEast => CursorIcon::ResizeNorthEast,
            ResizeDirection::SouthEast => CursorIcon::ResizeSouthEast,
            ResizeDirection::West => CursorIcon::ResizeWest,
            ResizeDirection::East => CursorIcon::ResizeEast,
            ResizeDirection::North => CursorIcon::ResizeNorth,
            ResizeDirection::South => CursorIcon::ResizeSouth,
        }
    }
}

fn edge_at(win: Rect, q: Pos2) -> Edge {
    let th = MARGIN + 3.0;
    let corner = 26.0;
    let (x, y) = (q.x - win.left(), q.y - win.top());
    if x < 130.0 && y < 70.0 && x >= 5.0 && y >= 5.0 {
        return Edge::default();
    }
    let mut e = Edge::default();
    if x < th {
        e.left = true;
    } else if x > win.width() - th {
        e.right = true;
    }
    if y < th {
        e.top = true;
    } else if y > win.height() - th {
        e.bottom = true;
    }
    if !e.any() {
        return e;
    }
    if e.left || e.right {
        if y < corner {
            e.top = true;
        } else if y > win.height() - corner {
            e.bottom = true;
        }
    }
    if e.top || e.bottom {
        if x < corner {
            e.left = true;
        } else if x > win.width() - corner {
            e.right = true;
        }
    }
    e
}

pub fn resize_handles(ui: &mut Ui, t: &Theme, win: Rect, card: Rect) {
    let ctx = ui.ctx().clone();
    let th = MARGIN + 3.0;
    let bands = [
        Rect::from_min_size(win.min, vec2(th, win.height())),
        Rect::from_min_max(pos2(win.right() - th, win.top()), win.max),
        Rect::from_min_size(win.min, vec2(win.width(), th)),
        Rect::from_min_max(pos2(win.left(), win.bottom() - th), win.max),
    ];
    let mut hovered: Option<(Edge, Pos2)> = None;
    for (i, b) in bands.iter().enumerate() {
        let resp: Response = ui.interact(*b, Id::unique(("resize-band", i)), Sense::click_and_drag());
        if let Some(q) = resp.hover_pos().or(resp.interact_pointer_pos()) {
            let e = edge_at(win, q);
            if e.any() {
                hovered = Some((e, q));
                if ctx.input(|i| i.pointer.primary_pressed()) {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(e.direction()));
                }
            }
        }
    }
    let Some((e, q)) = hovered else { return };
    ctx.set_cursor_icon(e.cursor());
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("resize-glow")));
    let color = alpha(t.accent, 0.85);
    let stroke = Stroke::new(3.5, color);
    let (r, gap, ext) = (CORNER, 4.0, 18.0);
    let corner = (e.left || e.right) && (e.top || e.bottom);
    if corner {
        let rr = r + gap;
        let cx = if e.left { card.left() + r } else { card.right() - r };
        let cy = if e.top { card.top() + r } else { card.bottom() - r };
        let a0: f32 = match (e.left, e.top) {
            (true, true) => 180.0,
            (false, true) => 270.0,
            (false, false) => 0.0,
            (true, false) => 90.0,
        };
        let c = pos2(cx, cy);
        let arc: Vec<Pos2> = (0..=24).map(|i| c + Vec2::angled((a0 + 90.0 * i as f32 / 24.0).to_radians()) * rr).collect();
        let first = arc[0];
        let last = *arc.last().unwrap();
        let mut pts = vec![first - (first - c).normalized().rot90() * ext];
        pts.extend(arc);
        pts.push(last + (last - c).normalized().rot90() * ext);
        p.circle_filled(pts[0], 1.75, color);
        p.circle_filled(*pts.last().unwrap(), 1.75, color);
        p.add(PathShape::line(pts, stroke));
    } else {
        let half = 32.0;
        if e.left || e.right {
            let x = if e.left { card.left() - gap } else { card.right() + gap };
            let y = q.y.clamp(card.top() + r + half, (card.bottom() - r - half).max(card.top() + r + half));
            round_line(&p, pos2(x, y - half), pos2(x, y + half), 3.5, color);
        } else {
            let y = if e.top { card.top() - gap } else { card.bottom() + gap };
            let x = q.x.clamp(card.left() + r + half, (card.right() - r - half).max(card.left() + r + half));
            round_line(&p, pos2(x - half, y), pos2(x + half, y), 3.5, color);
        }
    }
}
