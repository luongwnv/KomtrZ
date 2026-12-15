use crate::chrome;
use crate::data::{self, Frame, Monitor};
use crate::fmt;
use crate::icons::Icon;
use crate::pages::{self, Ctx, ProcState};
use crate::platform::NativeWindow;
use crate::settings::{Appearance, Settings};
use crate::theme::{self, Theme, alpha};
use crate::tray::{Tray, TrayAction};
use crate::widgets::{self as w, icon_glyph};
use egui::{Align, Align2, CursorIcon, Frame as EFrame, Layout, Margin, Rect, Sense, Stroke, Ui, ViewportCommand, pos2, vec2};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Overview,
    Cpu,
    Memory,
    Disk,
    Network,
    Processes,
    ThisPc,
    Settings,
    Gpu,
    Power,
    Activity,
    Apps,
    Bandwidth,
    Cleanup,
    Storage,
    Android,
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Cpu => "CPU",
            Self::Memory => "Memory",
            Self::Disk => "Disk",
            Self::Network => "Network",
            Self::Processes => "Processes",
            Self::ThisPc => {
                if cfg!(target_os = "macos") {
                    "This Mac"
                } else {
                    "This PC"
                }
            }
            Self::Settings => "Settings",
            Self::Gpu => "Graphics",
            Self::Power => "Power",
            Self::Activity => "Activity",
            Self::Apps => "Apps",
            Self::Bandwidth => "Bandwidth",
            Self::Cleanup => "Cleanup",
            Self::Storage => "Storage Map",
            Self::Android => "Android",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Overview => Icon::Overview,
            Self::Cpu => Icon::Cpu,
            Self::Memory => Icon::Memory,
            Self::Disk => Icon::Disk,
            Self::Network => Icon::Network,
            Self::Processes => Icon::Processes,
            Self::ThisPc => Icon::ThisPc,
            Self::Settings => Icon::Settings,
            Self::Gpu => Icon::Gpu,
            Self::Power => Icon::Power,
            Self::Activity => Icon::Activity,
            Self::Apps => Icon::Apps,
            Self::Bandwidth => Icon::Bandwidth,
            Self::Cleanup => Icon::Cleanup,
            Self::Storage => Icon::StorageMap,
            Self::Android => Icon::Android,
        }
    }

    pub fn full_height(self) -> bool {
        matches!(self, Self::Processes | Self::Apps | Self::Storage | Self::Android)
    }

    pub const SECTIONS: [(&'static str, &'static [Page]); 3] = [
        ("Monitor", &[Page::Overview, Page::Cpu, Page::Memory, Page::Disk, Page::Network, Page::Gpu, Page::Power, Page::Activity]),
        ("Manage", &[Page::Processes, Page::Apps, Page::Bandwidth, Page::Cleanup, Page::Storage, Page::Android]),
        ("System", &[Page::ThisPc, Page::Settings]),
    ];
}

const SIDEBAR_W: f32 = 232.0;

pub struct KomtrApp {
    monitor: Monitor,
    settings: Settings,
    saved: Settings,
    page: Page,
    procs: ProcState,
    tray: Option<Tray>,
    window: NativeWindow,
    chrome_key: Option<(bool, u32)>,
    visuals_key: Option<(bool, u32, bool)>,
    quitting: bool,
    hidden: bool,
    toast: Option<(String, Instant, bool)>,
    shot: Option<crate::shot::Shot>,
}

impl KomtrApp {
    pub fn new(cc: &eframe::CreationContext<'_>, settings: Settings) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        cc.egui_ctx.all_styles_mut(|s| s.interaction.selectable_labels = false);
        cc.egui_ctx.all_styles_mut(|s| {
            s.spacing.scroll = egui::style::ScrollStyle {
                floating: true,
                bar_width: 7.0,
                floating_width: 5.0,
                floating_allocated_width: 0.0,
                handle_min_length: 24.0,
                bar_inner_margin: 0.0,
                bar_outer_margin: 3.0,
                foreground_color: true,
                dormant_background_opacity: 0.0,
                active_background_opacity: 0.0,
                interact_background_opacity: 0.0,
                dormant_handle_opacity: if std::env::var_os("KOMTR_SHOW_SCROLL").is_some() { 0.45 } else { 0.0 },
                active_handle_opacity: 0.4,
                interact_handle_opacity: 0.55,
                ..egui::style::ScrollStyle::floating()
            };
        });
        cc.egui_ctx.options_mut(|o| o.max_passes = std::num::NonZeroUsize::new(2).unwrap());
        let monitor = Monitor::start(cc.egui_ctx.clone(), data::default_source(), settings.interval);
        let tray = if settings.tray_icon { Tray::new(&cc.egui_ctx, &settings) } else { None };
        crate::features::activity::start(&cc.egui_ctx);
        Self {
            monitor,
            saved: settings.clone(),
            settings,
            page: Page::Overview,
            procs: ProcState::default(),
            tray,
            window: NativeWindow::from_handle(cc),
            chrome_key: None,
            visuals_key: None,
            quitting: false,
            hidden: false,
            toast: None,
            shot: crate::shot::Shot::from_env(),
        }
        .with_start_page()
    }

    fn with_start_page(mut self) -> Self {
        if let Some(p) = crate::shot::Shot::page() {
            let all = Page::SECTIONS.iter().flat_map(|(_, p)| p.iter().copied());
            if let Some(p) = all.into_iter().find(|x| x.title().replace(' ', "").eq_ignore_ascii_case(&p)) {
                self.page = p;
            }
        }
        if let Ok(a) = std::env::var("KOMTR_APPEARANCE") {
            self.settings.appearance = if a == "dark" { Appearance::Dark } else { Appearance::Light };
            self.saved = self.settings.clone();
        }
        self
    }

    fn is_dark(&self, ctx: &egui::Context) -> bool {
        match self.settings.appearance {
            Appearance::Dark => true,
            Appearance::Light => false,
            Appearance::System => ctx.system_theme().map(|t| t == egui::Theme::Dark).unwrap_or(true),
        }
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        self.hidden = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }

    fn sidebar(&mut self, ui: &mut Ui, t: &Theme, f: &Frame) {
        let rect = ui.max_rect();
        ui.painter().rect_filled(Rect::from_min_max(pos2(rect.right() - 1.0, rect.top()), rect.max), 0.0, alpha(t.line, 0.6));
        let (drag, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
        chrome::drag_area(ui, drag, "sidebar");
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.add_space(18.0 - (ui.min_rect().left() - rect.left()));
            let (r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
            logo_mark(ui.painter(), t, r);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                w::text(ui, "KomtrZ", theme::semibold(15.0), t.ink);
                w::text(ui, self.monitor.machine.display_model(), theme::mono(11.0), t.ink_faint);
            });
        });
        ui.add_space(14.0);
        let bottom_h = 124.0;
        let list_h = (ui.available_height() - bottom_h - 12.0).max(80.0);
        egui::ScrollArea::vertical().id_salt("sidebar").max_height(list_h).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (section, pages) in Page::SECTIONS {
                ui.add_space(14.0);
                let (lr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 13.0), Sense::hover());
                let mut lu = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(Rect::from_min_max(pos2(rect.left() + 22.0, lr.top()), lr.max))
                        .layout(Layout::left_to_right(Align::Center)),
                );
                w::mono_label(&mut lu, section, t.ink_faint);
                ui.add_space(6.0);
                for p in pages {
                    if sidebar_row(ui, t, *p, self.page == *p, badge(*p, f)).clicked() {
                        self.page = *p;
                    }
                }
            }
        });
        if let Some(v) = f.s.disk.system() {
            let card = Rect::from_min_max(
                pos2(rect.left() + 12.0, rect.bottom() - 12.0 - bottom_h),
                pos2(rect.right() - 13.0, rect.bottom() - 12.0),
            );
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(card).layout(Layout::top_down(Align::Min)));
            let resp = EFrame::new().fill(t.raised).corner_radius(14.0).inner_margin(Margin::same(14)).show(&mut ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_height(bottom_h - 28.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.horizontal(|ui| {
                    w::mono_label(ui, &v.title(), t.ink_faint);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        icon_glyph(ui.painter(), r.center(), Icon::OpenArrow, 11.0, t.ink_faint);
                    });
                });
                let (n, u) = fmt::bytes_parts(v.available);
                w::value_unit(ui, t, &n, &format!("{u} free"), 20.0, t.ink);
                w::tick_meter(ui, t, v.used_fraction(), 36, t.primary, 14.0);
                w::text(ui, format!("{} of {} used", fmt::bytes(v.used()), fmt::bytes(v.total)), theme::mono(11.0), t.ink_faint);
            });
            let r = ui
                .interact(resp.response.rect, ui.scope_id().with("storage-card"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if r.clicked() {
                self.page = Page::Disk;
            }
        }
    }

    fn header(&mut self, ui: &mut Ui, t: &Theme, f: &Frame, lights_space: bool) {
        let bar = Rect::from_min_size(ui.max_rect().min - vec2(28.0, 0.0), vec2(ui.max_rect().width() + 50.0, 63.0));
        chrome::drag_area(ui, bar, "header");
        ui.horizontal(|ui| {
            ui.set_height(63.0);
            if lights_space {
                ui.add_space(86.0);
            }
            ui.add(egui::Label::new(egui::RichText::new(self.page.title()).font(theme::body(26.0)).color(t.ink)).selectable(false));
            if self.page == Page::Overview && ui.available_width() > 640.0 {
                ui.add_space(10.0);
                let (r, _) = ui.allocate_exact_size(vec2(1.0, 36.0), Sense::hover());
                ui.painter().rect_filled(r, 0.0, t.line);
                ui.add_space(10.0);
                machine_badge(ui, t, &self.monitor.machine, f.s.sys.uptime);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let paused = self.monitor.paused();
                let live = matches!(
                    self.page,
                    Page::Overview | Page::Cpu | Page::Memory | Page::Disk | Page::Network | Page::Gpu | Page::Power | Page::Processes
                );
                if live
                    && w::circle_button(
                        ui,
                        t,
                        if paused { Icon::Play } else { Icon::Pause },
                        34.0,
                        if paused { "Resume updates" } else { "Pause updates" },
                    )
                    .clicked()
                {
                    self.monitor.set_paused(!paused);
                }
                let mut iv = (self.settings.interval * 2.0).round() as i32;
                if live && w::pill_picker(ui, t, &mut iv, &[(1, "0.5s"), (2, "1s"), (4, "2s"), (10, "5s")], true) {
                    self.settings.interval = iv as f64 / 2.0;
                    self.monitor.set_interval(self.settings.interval);
                }
                let dark = t.dark;
                if w::circle_button(ui, t, if dark { Icon::Sun } else { Icon::Moon }, 34.0, "Switch light or dark").clicked() {
                    self.settings.appearance = if dark { Appearance::Light } else { Appearance::Dark };
                }
                let demo = f.source == "Mock"
                    || (!cfg!(windows)
                        && matches!(self.page, Page::Activity | Page::Apps | Page::Bandwidth | Page::Cleanup | Page::Storage)
                        && !mac_real(self.page));
                if demo {
                    w::tag(ui, t, "DEMO DATA", w::Tone::Warn, None).on_hover_text(if f.source == "Mock" {
                        "Started with sample data"
                    } else {
                        "This page shows sample data on this system for now"
                    });
                }
            });
        });
    }
}

fn badge(p: Page, f: &Frame) -> Option<String> {
    match p {
        Page::Cpu => Some(fmt::percent(f.s.cpu.total)),
        Page::Memory => Some(fmt::percent(f.s.mem.load())),
        Page::Disk => f.s.disk.system().map(|v| fmt::compact(v.available)),
        Page::Network => Some(format!("{}/s", fmt::compact(f.s.net.rx_rate + f.s.net.tx_rate))),
        Page::Processes => Some(f.s.sys.process_count.to_string()),
        Page::Gpu => f.s.gpu.available.then(|| fmt::percent(f.s.gpu.device)),
        Page::Power => f.s.power.draw().map(|w| format!("{w:.1}W")),
        Page::Activity => crate::features::activity::today_badge(),
        _ => None,
    }
}

fn sidebar_row(ui: &mut Ui, t: &Theme, page: Page, selected: bool, badge: Option<String>) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
    let r = rect.shrink2(vec2(10.0, 0.0));
    let p = ui.painter();
    if selected {
        p.rect_filled(r.translate(vec2(0.0, 1.0)), 8.0, alpha(egui::Color32::BLACK, 0.04));
        p.rect_filled(r, 8.0, t.raised);
    } else if resp.hovered() {
        p.rect_filled(r, 8.0, alpha(t.ink_ghost, 0.45));
    }
    let fg = if selected { t.ink } else { t.ink_soft };
    icon_glyph(p, pos2(r.left() + 19.0, r.center().y), page.icon(), 15.0, fg);
    p.text(
        pos2(r.left() + 38.0, r.center().y),
        Align2::LEFT_CENTER,
        page.title(),
        if selected { theme::medium(13.0) } else { theme::body(13.0) },
        fg,
    );
    if let Some(b) = badge {
        p.text(pos2(r.right() - 10.0, r.center().y), Align2::RIGHT_CENTER, b, theme::mono(11.0), t.ink_faint);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn logo_mark(p: &egui::Painter, t: &Theme, r: Rect) {
    let s = r.width();
    p.rect_filled(r, s * 0.24, t.raised);
    p.rect_stroke(r, s * 0.24, Stroke::new(1.0, t.line), egui::StrokeKind::Inside);
    let colors = [t.ink, t.ink, t.ink, t.ink_faint, t.accent, t.ink_ghost];
    let bw = s * 0.075;
    let gap = s * 0.055;
    let total = colors.len() as f32 * bw + (colors.len() - 1) as f32 * gap;
    let mut x = r.left() + (s - total) / 2.0;
    for c in colors {
        p.rect_filled(Rect::from_min_size(pos2(x, r.top() + s * 0.3), vec2(bw, s * 0.4)), bw * 0.35, c);
        x += bw + gap;
    }
}

fn machine_badge(ui: &mut Ui, t: &Theme, m: &data::MachineInfo, uptime: f64) {
    let (r, _) = ui.allocate_exact_size(vec2(64.0, 50.0), Sense::hover());
    w::machine_image(ui, t, r.expand2(vec2(0.0, 4.0)), m);
    ui.add_space(6.0);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.add_space(8.0);
        w::text(ui, &m.host, theme::semibold(14.0), t.ink);
        w::text(ui, format!("Uptime: {}", fmt::uptime_long(uptime)), theme::body(12.0), t.ink_soft);
    });
    ui.add_space(18.0);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.add_space(8.0);
        w::text(ui, m.display_model(), theme::semibold(14.0), t.ink);
        w::text(ui, &m.cpu_brand, theme::body(12.0), t.ink_soft);
    });
}

impl eframe::App for KomtrApp {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if self.shot.is_some() {
            raw_input.events.clear();
            raw_input.dropped_files.clear();
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        crate::features::activity::save();
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let actions = self.tray.as_ref().map(|t| t.poll()).unwrap_or_default();
        for a in actions {
            match a {
                TrayAction::Show => self.show_window(ctx),
                TrayAction::Quit => {
                    self.quitting = true;
                    if self.hidden {
                        self.show_window(ctx);
                    }
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
        if let Some(tray) = &mut self.tray {
            let a = theme::hex(self.settings.accent);
            tray.update(&self.monitor.frame(), [a.r(), a.g(), a.b()], &self.settings);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let dark = self.is_dark(&ctx);
        let t = Theme::new(dark, self.settings.accent, self.settings.colorful).with_primary(self.settings.primary);
        crate::fmt::set_net_bits(self.settings.net_bits);
        let vkey = (dark, self.settings.accent, self.settings.colorful);
        if self.visuals_key != Some(vkey) {
            ctx.set_visuals(t.visuals());
            self.visuals_key = Some(vkey);
        }
        if let Some(p) = crate::features::machine_photo::update(&ctx, self.settings.machine_photo_online) {
            self.monitor.machine.photo_source = p.as_ref().map(|x| x.1.clone()).unwrap_or_default();
            self.monitor.machine.photo = p.map(|x| x.0);
        }
        let ckey = (dark, self.settings.accent);
        if self.chrome_key != Some(ckey) {
            self.window.apply_chrome(dark, t.canvas, t.ink);
            self.chrome_key = Some(ckey);
        }

        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting && self.settings.close_to_tray && self.tray.is_some() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            self.hidden = true;
        }

        let f: Arc<Frame> = self.monitor.frame();
        let geo = chrome::geometry(&ctx);
        let win = ui.max_rect();
        let card = win.shrink(geo.margin);
        chrome::paint_backdrop(ui.painter(), &t, card, geo.corner);
        let show_sidebar = self.settings.sidebar;
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(card).layout(Layout::top_down(Align::Min)));
        inner.set_clip_rect(card);
        if show_sidebar {
            let side = Rect::from_min_size(card.min, vec2(SIDEBAR_W, card.height()));
            let cr = geo.corner as u8;
            inner.painter().rect_filled(side, egui::CornerRadius { nw: cr, sw: cr, ne: 0, se: 0 }, t.sidebar);
            egui::Panel::left("sidebar")
                .exact_size(SIDEBAR_W)
                .resizable(false)
                .show_separator_line(false)
                .frame(EFrame::new())
                .show(&mut inner, |ui| self.sidebar(ui, &t, &f));
        }

        egui::CentralPanel::no_frame().frame(EFrame::new()).show(&mut inner, |ui| {
            EFrame::new()
                .inner_margin(Margin { left: 28, right: 22, top: 0, bottom: 0 })
                .show(ui, |ui| self.header(ui, &t, &f, !show_sidebar));
            let mut c = Ctx {
                t,
                f: f.clone(),
                machine: &self.monitor.machine,
                settings: &mut self.settings,
                nav: None,
                procs: &mut self.procs,
                toast: None,
                source: f.source,
                sticky: None,
            };
            if self.page.full_height() {
                EFrame::new().inner_margin(Margin { left: 24, right: 24, top: 0, bottom: 18 }).show(ui, |ui| match self.page {
                    Page::Processes => pages::processes::show(ui, &mut c),
                    Page::Gpu if Page::Gpu.full_height() => pages::gpu::show(ui, &mut c),
                    Page::Power if Page::Power.full_height() => pages::power::show(ui, &mut c),
                    Page::Activity if Page::Activity.full_height() => pages::activity::show(ui, &mut c),
                    Page::Apps if Page::Apps.full_height() => pages::apps::show(ui, &mut c),
                    Page::Bandwidth if Page::Bandwidth.full_height() => pages::bandwidth::show(ui, &mut c),
                    Page::Cleanup if Page::Cleanup.full_height() => pages::cleanup::show(ui, &mut c),
                    Page::Storage if Page::Storage.full_height() => pages::storage::show(ui, &mut c),
                    Page::Android if Page::Android.full_height() => pages::android::show(ui, &mut c),
                    _ => {}
                });
            } else {
                let out = egui::ScrollArea::vertical().id_salt(("page", self.page as u8)).auto_shrink([false, false]).show(ui, |ui| {
                    EFrame::new().inner_margin(Margin { left: 24, right: 24, top: 2, bottom: 28 }).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = w::GAP;
                        match self.page {
                            Page::Overview => pages::overview::show(ui, &mut c),
                            Page::Cpu => pages::cpu::show(ui, &mut c),
                            Page::Memory => pages::memory::show(ui, &mut c),
                            Page::Disk => pages::disk::show(ui, &mut c),
                            Page::Network => pages::network::show(ui, &mut c),
                            Page::ThisPc => pages::this_pc::show(ui, &mut c),
                            Page::Settings => pages::settings::show(ui, &mut c),
                            Page::Gpu => pages::gpu::show(ui, &mut c),
                            Page::Power => pages::power::show(ui, &mut c),
                            Page::Activity => pages::activity::show(ui, &mut c),
                            Page::Apps => pages::apps::show(ui, &mut c),
                            Page::Bandwidth => pages::bandwidth::show(ui, &mut c),
                            Page::Cleanup => pages::cleanup::show(ui, &mut c),
                            Page::Storage => pages::storage::show(ui, &mut c),
                            Page::Android => pages::android::show(ui, &mut c),
                            Page::Processes => {}
                        }
                    });
                });
                if let Some(st) = &c.sticky {
                    let threshold = 70.0;
                    let h = 54.0;
                    let prog = ((out.state.clamped_offset().y - threshold) / h).clamp(0.0, 1.0);
                    if prog > 0.0 {
                        let view = out.inner_rect;
                        let bar = Rect::from_min_size(pos2(view.left(), view.top() + (prog - 1.0) * h), vec2(view.width(), h));
                        let clip = Rect::from_min_size(view.min, vec2(view.width(), h));
                        let mut sui = ui.new_child(
                            egui::UiBuilder::new().max_rect(bar.shrink2(vec2(24.0, 0.0))).layout(Layout::left_to_right(Align::Center)),
                        );
                        sui.set_clip_rect(clip);
                        sui.painter().rect_filled(bar, 0.0, t.canvas);
                        sui.painter().rect_filled(
                            Rect::from_min_size(pos2(bar.left(), bar.bottom() - 1.0), vec2(bar.width(), 1.0)),
                            0.0,
                            alpha(t.line, prog),
                        );
                        pages::sticky_bar(&mut sui, &t, st);
                    }
                }
            }
            if let Some(p) = c.nav {
                self.page = p;
            }
            if let Some((msg, err)) = c.toast {
                self.toast = Some((msg, Instant::now(), err));
            }
        });

        chrome::paint_border(ui.painter(), &t, card, geo.corner);
        let focused = self.shot.is_some() || ctx.input(|i| i.viewport().focused.unwrap_or(true));
        chrome::traffic_lights(ui, card.min, focused);
        let toggle = Rect::from_min_size(card.min + vec2(78.0, 17.5), vec2(28.0, 28.0));
        let mut tui = ui.new_child(egui::UiBuilder::new().max_rect(toggle));
        let tip = if show_sidebar { "Hide sidebar" } else { "Show sidebar" };
        if w::square_button(&mut tui, &t, Icon::Sidebar, 28.0, false, true, tip).clicked() {
            self.settings.sidebar = !show_sidebar;
        }
        if geo.resizable {
            chrome::resize_handles(ui, &t, win, card);
        }

        if let Some((msg, at, err)) = &self.toast {
            if at.elapsed() < Duration::from_secs(3) {
                let screen = ctx.content_rect();
                let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("toast")));
                let g = painter.layout_no_wrap(msg.clone(), theme::medium(13.0), t.inverse);
                let r = Rect::from_center_size(pos2(screen.center().x + 120.0, screen.bottom() - 46.0), vec2(g.size().x + 32.0, 36.0));
                painter.rect_filled(r, 18.0, if *err { t.danger } else { t.selected });
                painter.galley(r.center() - g.size() / 2.0, g, t.inverse);
                ctx.request_repaint_after(Duration::from_millis(250));
            } else {
                self.toast = None;
            }
        }

        if let Some(shot) = &mut self.shot {
            shot.step(&ctx, f.tick);
        }

        if self.settings != self.saved {
            if self.settings.interval != self.saved.interval {
                self.monitor.set_interval(self.settings.interval);
            }
            let bar = |s: &crate::settings::Settings| (s.tray_icon, s.menu_bar.clone(), s.menu_bar_names, s.menu_bar_style);
            if bar(&self.settings) != bar(&self.saved) {
                self.tray = None;
                self.tray =
                    if self.settings.tray_icon && !self.settings.menu_bar.is_empty() { Tray::new(&ctx, &self.settings) } else { None };
            }
            if self.settings.open_at_login != self.saved.open_at_login
                && let Err(e) = crate::features::login::set(self.settings.open_at_login)
            {
                self.settings.open_at_login = self.saved.open_at_login;
                self.toast = Some((format!("Couldn't change Open at login: {e}"), Instant::now(), true));
            }
            self.settings.save();
            self.saved = self.settings.clone();
        }
    }
}

fn mac_real(p: Page) -> bool {
    cfg!(target_os = "macos") && matches!(p, Page::Activity | Page::Cleanup | Page::Apps | Page::Storage)
}
