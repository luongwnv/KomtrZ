#[cfg(target_os = "linux")]
pub mod linhw;
pub mod live;
#[cfg(target_os = "macos")]
pub mod machw;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod mock;
#[cfg(windows)]
pub mod win;
#[cfg(windows)]
pub mod winhw;

use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct History {
    cap: usize,
    data: VecDeque<f64>,
}

impl History {
    pub fn new(cap: usize) -> Self {
        Self { cap, data: VecDeque::with_capacity(cap) }
    }

    pub fn push(&mut self, v: f64) {
        if self.data.len() == self.cap {
            self.data.pop_front();
        }
        self.data.push_back(if v.is_finite() { v } else { 0.0 });
    }

    pub fn capacity(&self) -> usize {
        self.cap
    }

    pub fn values(&self) -> Vec<f64> {
        self.data.iter().copied().collect()
    }

    pub fn padded(&self) -> Vec<f64> {
        let mut v = vec![0.0; self.cap - self.data.len()];
        v.extend(self.data.iter().copied());
        v
    }
}

#[derive(Clone, Debug, Default)]
pub struct CpuSnap {
    pub total: f64,
    pub user: f64,
    pub kernel: f64,
    pub per_core: Vec<f64>,
    pub freq_mhz: u64,
    pub kinds: Vec<CoreKind>,
    pub perf_cores: Option<usize>,
    pub eff_cores: Option<usize>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreKind {
    Performance,
    Efficiency,
}

impl CoreKind {
    pub fn letter(self) -> &'static str {
        match self {
            Self::Performance => "P",
            Self::Efficiency => "E",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MemSnap {
    pub total: f64,
    pub available: f64,
    pub in_use: f64,
    pub modified: f64,
    pub standby: f64,
    pub free: f64,
    pub commit_used: f64,
    pub commit_limit: f64,
    pub paged_pool: f64,
    pub nonpaged_pool: f64,
    pub swap_total: f64,
    pub swap_used: f64,
    pub mac: Option<MacMem>,
}

#[derive(Clone, Debug, Default)]
pub struct MacMem {
    pub app: f64,
    pub wired: f64,
    pub compressed: f64,
    pub cached: f64,
    pub free: f64,
    pub page_ins: u64,
    pub page_outs: u64,
    pub swap_outs: u64,
    pub compressions: u64,
    pub pressure: u8,
}

impl MacMem {
    pub fn pressure_title(&self) -> &'static str {
        match self.pressure {
            2 => "Elevated",
            4 => "Critical",
            _ => "Normal",
        }
    }
}

impl MemSnap {
    pub fn used(&self) -> f64 {
        if let Some(m) = &self.mac {
            return m.app + m.wired + m.compressed;
        }
        (self.total - self.available).max(0.0)
    }

    pub fn load(&self) -> f64 {
        if self.total > 0.0 { self.used() / self.total } else { 0.0 }
    }

    pub fn commit_fraction(&self) -> f64 {
        if self.commit_limit > 0.0 { self.commit_used / self.commit_limit } else { 0.0 }
    }
}

#[derive(Clone, Debug)]
pub struct Volume {
    pub label: String,
    pub mount: String,
    pub fs: String,
    pub total: f64,
    pub available: f64,
    pub removable: bool,
    pub kind: String,
}

impl Volume {
    pub fn used(&self) -> f64 {
        (self.total - self.available).max(0.0)
    }

    pub fn used_fraction(&self) -> f64 {
        if self.total > 0.0 { self.used() / self.total } else { 0.0 }
    }

    pub fn title(&self) -> String {
        let mount = self.mount.trim_end_matches(['\\', '/']);
        if self.label.is_empty() {
            if mount.is_empty() { "/".to_string() } else { mount.to_string() }
        } else if self.label == mount || !mount.ends_with(':') {
            self.label.clone()
        } else {
            format!("{} ({})", self.label, mount)
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DiskSnap {
    pub volumes: Vec<Volume>,
    pub read_rate: f64,
    pub write_rate: f64,
    pub total_read: f64,
    pub total_written: f64,
}

impl DiskSnap {
    pub fn system(&self) -> Option<&Volume> {
        self.volumes.iter().find(|v| v.mount.eq_ignore_ascii_case("C:\\") || v.mount == "/").or_else(|| self.volumes.first())
    }
}

#[derive(Clone, Debug)]
pub struct Iface {
    pub name: String,
    pub kind: IfaceKind,
    pub mac: String,
    pub ipv4: Vec<String>,
    pub ipv6: Vec<String>,
    pub up: bool,
    pub link_speed: Option<u64>,
    pub rx_rate: f64,
    pub tx_rate: f64,
    pub total_rx: f64,
    pub total_tx: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IfaceKind {
    WiFi,
    Ethernet,
    Virtual,
    Loopback,
    Other,
}

impl IfaceKind {
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn from_name(name: &str) -> Self {
        let n = name.to_ascii_lowercase();
        if n.contains("loopback") || n == "lo" || n == "lo0" {
            Self::Loopback
        } else if n.contains("wi-fi") || n.contains("wifi") || n.contains("wlan") || n.contains("wireless") || n == "en0" {
            Self::WiFi
        } else if n.starts_with("vethernet")
            || n.contains("virtual")
            || n.contains("vmware")
            || n.contains("vbox")
            || n.contains("tailscale")
            || n.contains("wsl")
            || n.starts_with("utun")
            || n.starts_with("bridge")
        {
            Self::Virtual
        } else if n.contains("ethernet") || n.starts_with("en") || n.starts_with("eth") {
            Self::Ethernet
        } else {
            Self::Other
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::WiFi => "Wi-Fi",
            Self::Ethernet => "Ethernet",
            Self::Virtual => "Virtual",
            Self::Loopback => "Loopback",
            Self::Other => "Network",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct NetSnap {
    pub interfaces: Vec<Iface>,
    pub rx_rate: f64,
    pub tx_rate: f64,
    pub total_rx: f64,
    pub total_tx: f64,
    pub latency: Option<f64>,
}

impl NetSnap {
    pub fn primary(&self) -> Option<&Iface> {
        self.interfaces
            .iter()
            .filter(|i| i.up && !i.ipv4.is_empty() && matches!(i.kind, IfaceKind::WiFi | IfaceKind::Ethernet | IfaceKind::Other))
            .max_by(|a, b| (a.total_rx + a.total_tx).total_cmp(&(b.total_rx + b.total_tx)))
    }
}

#[derive(Clone, Debug)]
pub struct Conn {
    pub local: String,
    pub remote: String,
    pub state: &'static str,
    pub pid: u32,
}

#[derive(Clone, Debug)]
pub struct Proc {
    pub pid: u32,
    pub parent: Option<u32>,
    pub name: String,
    pub exe: String,
    pub user: String,
    pub mine: bool,
    pub cpu: f64,
    pub memory: f64,
    pub threads: Option<u32>,
    pub read_rate: f64,
    pub write_rate: f64,
    pub started: u64,
    pub bundle: Option<std::sync::Arc<Bundle>>,
    pub watts: Option<f64>,
}

#[derive(Debug)]
pub struct Bundle {
    pub path: String,
    pub name: String,
}

impl Proc {
    pub fn app_name(&self) -> String {
        let n = self.name.strip_suffix(".exe").or_else(|| self.name.strip_suffix(".EXE")).unwrap_or(&self.name);
        n.to_string()
    }
}

#[derive(Clone, Debug)]
pub struct AppGroup {
    pub name: String,
    pub count: usize,
    pub cpu: f64,
    pub memory: f64,
    pub disk_rate: f64,
    pub top_pid: u32,
    pub exe: String,
}

#[derive(Clone, Debug, Default)]
pub struct GpuSnap {
    pub available: bool,
    pub name: String,
    pub vram: f64,
    pub device: f64,
    pub three_d: f64,
    pub copy: f64,
    pub video_decode: f64,
    pub video_encode: f64,
    pub compute: f64,
    pub dedicated_used: f64,
    pub shared_used: f64,
    pub tiler: Option<f64>,
    pub cores: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct Display {
    pub name: String,
    pub resolution: String,
    pub refresh: String,
    pub main: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Battery {
    pub percent: f64,
    pub charging: bool,
    pub on_ac: bool,
    pub time_remaining: Option<f64>,
    pub design_mwh: Option<f64>,
    pub full_mwh: Option<f64>,
    pub cycles: Option<u32>,
    pub temperature: Option<f64>,
    pub rate_w: Option<f64>,
}

impl Battery {
    pub fn health(&self) -> Option<f64> {
        match (self.full_mwh, self.design_mwh) {
            (Some(f), Some(d)) if d > 0.0 => Some((f / d).min(1.0)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct WakeRequest {
    pub process: String,
    pub exe: String,
    pub reason: String,
    pub display: bool,
}

#[derive(Clone, Debug, Default)]
pub struct PowerSnap {
    pub battery: Option<Battery>,
    pub on_ac: bool,
    pub saver: bool,
    pub mode: String,
    pub requests: Option<Vec<WakeRequest>>,
    pub cpu_w: Option<f64>,
    pub gpu_w: Option<f64>,
    pub ane_w: Option<f64>,
    pub dram_w: Option<f64>,
    pub system_in: Option<f64>,
    #[allow(dead_code)]
    pub adapter_w: Option<f64>,
}

impl PowerSnap {
    pub fn soc_w(&self) -> Option<f64> {
        if self.cpu_w.is_none() && self.gpu_w.is_none() {
            return None;
        }
        Some(self.cpu_w.unwrap_or(0.0) + self.gpu_w.unwrap_or(0.0) + self.ane_w.unwrap_or(0.0) + self.dram_w.unwrap_or(0.0))
    }

    pub fn draw(&self) -> Option<f64> {
        self.soc_w()
            .or(self.system_in)
            .or_else(|| self.battery.as_ref().filter(|b| !b.on_ac && !b.charging).and_then(|b| b.rate_w).map(f64::abs))
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn power_mode_title(guid: &str) -> &'static str {
    match guid.trim().trim_matches(|c| c == '{' || c == '}').to_ascii_lowercase().as_str() {
        "961cc777-2547-4f9d-8174-7d86181b8a7a" => "Best power efficiency",
        "3af9b8d9-7c97-431d-ad78-34a8bfea439f" => "Better performance",
        "ded574b5-45a0-4f42-8737-46345c09c238" => "Best performance",
        _ => "Balanced",
    }
}

pub struct LatencyProbe {
    value: Arc<Mutex<Option<f64>>>,
    last: Option<Instant>,
    busy: Arc<AtomicBool>,
}

impl LatencyProbe {
    pub fn new() -> Self {
        Self { value: Arc::new(Mutex::new(None)), last: None, busy: Arc::new(AtomicBool::new(false)) }
    }

    pub fn poll(&mut self) -> Option<f64> {
        let due = self.last.is_none_or(|l| l.elapsed() > Duration::from_secs(10));
        if due && !self.busy.swap(true, Ordering::AcqRel) {
            self.last = Some(Instant::now());
            let (value, busy) = (self.value.clone(), self.busy.clone());
            std::thread::spawn(move || {
                let addr = std::net::SocketAddr::from(([1, 1, 1, 1], 443));
                let start = Instant::now();
                let ms = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(3))
                    .ok()
                    .map(|_| start.elapsed().as_secs_f64() * 1000.0);
                *value.lock() = ms;
                busy.store(false, Ordering::Release);
            });
        }
        *self.value.lock()
    }
}

#[derive(Clone, Debug, Default)]
pub struct SysSnap {
    pub uptime: f64,
    pub process_count: usize,
    pub thread_count: Option<u64>,
    pub handle_count: Option<u64>,
    pub queue_length: Option<f64>,
    pub load_avg: Option<[f64; 3]>,
}

#[derive(Clone, Debug)]
pub struct Sensor {
    pub name: String,
    pub celsius: f64,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub group: &'static str,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thermal {
    Nominal,
    Fair,
    Serious,
    Critical,
}

impl Thermal {
    #[allow(dead_code)]
    pub fn name(self) -> &'static str {
        match self {
            Self::Nominal => "Nominal",
            Self::Fair => "Fair",
            Self::Serious => "Serious",
            Self::Critical => "Critical",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Nominal => "Nominal",
            Self::Fair => "Slightly warm",
            Self::Serious => "Slowed to cool",
            Self::Critical => "Throttled hard",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SensorSnap {
    pub readings: Vec<Sensor>,
    pub cpu_temp: Option<f64>,
    pub thermal: Option<Thermal>,
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormFactor {
    Laptop,
    Convertible,
    Desktop,
    Tower,
    Mini,
    AllInOne,
    Tablet,
    Server,
    Unknown,
}

impl FormFactor {
    pub fn title(self) -> &'static str {
        match self {
            Self::Laptop => "Laptop",
            Self::Convertible => "2-in-1",
            Self::Desktop => "Desktop",
            Self::Tower => "Tower",
            Self::Mini => "Mini PC",
            Self::AllInOne => "All-in-one",
            Self::Tablet => "Tablet",
            Self::Server => "Server",
            Self::Unknown => "PC",
        }
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn from_smbios_chassis(code: u8) -> Self {
        match code & 0x7F {
            3..=5 => Self::Desktop,
            6 | 7 => Self::Tower,
            8 | 9 | 10 | 14 => Self::Laptop,
            31 | 32 => Self::Convertible,
            11 | 30 => Self::Tablet,
            13 => Self::AllInOne,
            15 | 16 | 35 | 36 => Self::Mini,
            17 | 23 | 28 | 29 => Self::Server,
            _ => Self::Unknown,
        }
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn chassis_from_smbios(data: &[u8]) -> Option<FormFactor> {
    let mut i = 0;
    while i + 4 <= data.len() {
        let kind = data[i];
        let len = data[i + 1] as usize;
        if len < 4 || i + len > data.len() {
            return None;
        }
        if kind == 3 && len > 5 {
            return Some(FormFactor::from_smbios_chassis(data[i + 5]));
        }
        if kind == 127 {
            return None;
        }
        let mut j = i + len;
        while j + 1 < data.len() && !(data[j] == 0 && data[j + 1] == 0) {
            j += 1;
        }
        i = j + 2;
    }
    None
}

#[derive(Clone, Debug)]
pub struct MachineInfo {
    pub host: String,
    pub manufacturer: String,
    pub model: String,
    pub family: String,
    pub form: FormFactor,
    pub os: String,
    pub os_build: String,
    pub cpu_brand: String,
    pub cores_physical: usize,
    pub cores_logical: usize,
    pub memory: f64,
    pub displays: Vec<Display>,
    pub photo: Option<std::path::PathBuf>,
    pub photo_source: String,
}

impl MachineInfo {
    pub fn display_model(&self) -> String {
        let generic = |s: &str| {
            let l = s.to_ascii_lowercase();
            s.trim().is_empty() || l.contains("to be filled") || l.contains("system product name") || l == "default string" || l == "none"
        };
        if self.manufacturer.starts_with("Apple") && !generic(&self.model) {
            return self.model.clone();
        }
        match (generic(&self.manufacturer), generic(&self.model)) {
            (false, false) if self.model.starts_with(&self.manufacturer) => self.model.clone(),
            (false, false) => format!("{} {}", self.manufacturer, self.model),
            (true, false) => self.model.clone(),
            (false, true) => format!("{} {}", self.manufacturer, self.form.title()),
            (true, true) => self.form.title().to_string(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub cpu: CpuSnap,
    pub mem: MemSnap,
    pub disk: DiskSnap,
    pub net: NetSnap,
    pub procs: Vec<Proc>,
    pub sys: SysSnap,
    pub conns: Option<Vec<Conn>>,
    pub gpu: GpuSnap,
    pub power: PowerSnap,
    pub sensors: SensorSnap,
}

pub trait Source: Send + 'static {
    fn name(&self) -> &'static str;
    fn machine(&mut self) -> MachineInfo;
    fn sample(&mut self, dt: f64, tick: u64) -> Sample;
}

#[derive(Clone)]
pub struct Histories {
    pub cpu: History,
    pub user: History,
    pub kernel: History,
    pub mem: History,
    pub commit: History,
    pub read: History,
    pub write: History,
    pub rx: History,
    pub tx: History,
    pub gpu: History,
    pub power: History,
    pub cores: Vec<History>,
}

impl Histories {
    fn new() -> Self {
        let h = || History::new(90);
        Self {
            cpu: h(),
            user: h(),
            kernel: h(),
            mem: h(),
            commit: h(),
            read: h(),
            write: h(),
            rx: h(),
            tx: h(),
            gpu: h(),
            power: h(),
            cores: vec![],
        }
    }
}

pub struct Frame {
    pub s: Sample,
    pub h: Histories,
    pub conns: Vec<Conn>,
    pub groups: Vec<AppGroup>,
    pub tick: u64,
    pub source: &'static str,
}

impl Frame {
    fn empty(source: &'static str) -> Self {
        Self { s: Sample::default(), h: Histories::new(), conns: vec![], groups: vec![], tick: 0, source }
    }

    pub fn thread_total(&self) -> Option<u64> {
        self.s.sys.thread_count.or_else(|| {
            let n: u64 = self.s.procs.iter().filter_map(|p| p.threads.map(u64::from)).sum();
            (n > 0).then_some(n)
        })
    }
}

pub fn group_by_app(procs: &[Proc]) -> Vec<AppGroup> {
    let mut map: HashMap<String, AppGroup> = HashMap::new();
    let mut top_mem: HashMap<String, f64> = HashMap::new();
    for p in procs {
        let key = p.bundle.as_ref().map(|b| b.path.clone()).unwrap_or_else(|| p.app_name());
        let g = map.entry(key.clone()).or_insert_with(|| AppGroup {
            name: p.bundle.as_ref().map(|b| b.name.clone()).unwrap_or_else(|| key.clone()),
            count: 0,
            cpu: 0.0,
            memory: 0.0,
            disk_rate: 0.0,
            top_pid: p.pid,
            exe: p.bundle.as_ref().map(|b| b.path.clone()).unwrap_or_else(|| p.exe.clone()),
        });
        g.count += 1;
        g.cpu += p.cpu;
        g.memory += p.memory;
        g.disk_rate += p.read_rate + p.write_rate;
        let best = top_mem.entry(key).or_insert(-1.0);
        if p.memory > *best {
            *best = p.memory;
            g.top_pid = p.pid;
            if p.bundle.is_none() && !p.exe.is_empty() {
                g.exe = p.exe.clone();
            }
        }
    }
    map.into_values().collect()
}

pub struct Monitor {
    latest: Arc<Mutex<Arc<Frame>>>,
    interval_ms: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    pub machine: MachineInfo,
}

impl Monitor {
    pub fn start(ctx: egui::Context, mut source: Box<dyn Source>, interval: f64) -> Self {
        let machine = source.machine();
        let latest = Arc::new(Mutex::new(Arc::new(Frame::empty(source.name()))));
        let interval_ms = Arc::new(AtomicU64::new((interval * 1000.0) as u64));
        let paused = Arc::new(AtomicBool::new(false));
        let (l, im, p) = (latest.clone(), interval_ms.clone(), paused.clone());
        std::thread::Builder::new().name("komtr-sampler".into()).spawn(move || sampler_loop(ctx, source, l, im, p)).expect("spawn sampler");
        Self { latest, interval_ms, paused, machine }
    }

    pub fn frame(&self) -> Arc<Frame> {
        self.latest.lock().clone()
    }

    pub fn set_interval(&self, secs: f64) {
        self.interval_ms.store((secs * 1000.0).max(250.0) as u64, Ordering::Relaxed);
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }
}

fn sampler_loop(
    ctx: egui::Context,
    mut source: Box<dyn Source>,
    latest: Arc<Mutex<Arc<Frame>>>,
    interval_ms: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
) {
    let mut h = Histories::new();
    let mut conns: Vec<Conn> = vec![];
    let mut tick: u64 = 0;
    let mut last = Instant::now();
    let name = source.name();
    loop {
        let started = Instant::now();
        if !paused.load(Ordering::Relaxed) {
            let dt = last.elapsed().as_secs_f64().max(0.05);
            last = Instant::now();
            let s = source.sample(dt, tick);
            h.cpu.push(s.cpu.total);
            h.user.push(s.cpu.user);
            h.kernel.push(s.cpu.kernel);
            h.mem.push(s.mem.load());
            h.commit.push(s.mem.commit_fraction());
            h.gpu.push(s.gpu.device);
            h.power.push(s.power.draw().unwrap_or(0.0));
            h.read.push(s.disk.read_rate);
            h.write.push(s.disk.write_rate);
            h.rx.push(s.net.rx_rate);
            h.tx.push(s.net.tx_rate);
            if h.cores.len() != s.cpu.per_core.len() {
                h.cores = s.cpu.per_core.iter().map(|_| History::new(40)).collect();
            }
            for (c, v) in h.cores.iter_mut().zip(&s.cpu.per_core) {
                c.push(*v);
            }
            if let Some(c) = &s.conns {
                conns = c.clone();
            }
            let groups = group_by_app(&s.procs);
            let frame = Frame { s, h: h.clone(), conns: conns.clone(), groups, tick, source: name };
            *latest.lock() = Arc::new(frame);
            tick += 1;
            ctx.request_repaint();
        }
        let wait = Duration::from_millis(interval_ms.load(Ordering::Relaxed));
        while started.elapsed() < wait {
            std::thread::sleep(Duration::from_millis(50).min(wait.saturating_sub(started.elapsed())));
            if started.elapsed() + Duration::from_millis(1) >= Duration::from_millis(interval_ms.load(Ordering::Relaxed)) {
                break;
            }
        }
    }
}

pub fn quit_process(pid: u32, force: bool) -> bool {
    use sysinfo::{Pid, ProcessesToUpdate, Signal, System};
    let Ok(mut s) = System::new() else { return false };
    let p = Pid::from_u32(pid);
    s.refresh_processes(ProcessesToUpdate::Some(&[p]), true);
    let Some(proc_) = s.process(p) else { return false };
    if force || cfg!(windows) {
        return proc_.kill();
    }
    proc_.kill_with(Signal::Term).unwrap_or_else(|| proc_.kill())
}

pub fn open_url(url: &str) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("/usr/bin/open").arg(url).spawn();
    #[cfg(windows)]
    let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

pub fn reveal_in_files(path: &str) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("/usr/bin/open").arg("-R").arg(path).spawn();
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(format!("/select,{path}")).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(std::path::Path::new(path).parent().unwrap_or(std::path::Path::new("/"))).spawn();
}

pub fn default_source() -> Box<dyn Source> {
    let forced = std::env::var("KOMTR_SOURCE").ok();
    let mock = match forced.as_deref() {
        Some("mock") => true,
        Some("live") => false,
        _ => false,
    };
    if std::env::args().any(|a| a == "--mock") || mock { Box::new(mock::MockSource::new()) } else { Box::new(live::LiveSource::new()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smbios_chassis_is_found_after_strings() {
        let mut t = vec![0u8, 4, 0, 0];
        t.extend_from_slice(b"Vendor\0\0");
        t.extend_from_slice(&[3, 6, 0, 0, 0, 10]);
        t.extend_from_slice(&[0, 0]);
        t.extend_from_slice(&[127, 4, 0, 0, 0, 0]);
        assert_eq!(chassis_from_smbios(&t), Some(FormFactor::Laptop));
    }

    #[test]
    fn history_pads_to_capacity() {
        let mut h = History::new(4);
        h.push(1.0);
        h.push(2.0);
        assert_eq!(h.padded(), vec![0.0, 0.0, 1.0, 2.0]);
        for v in 0..10 {
            h.push(v as f64);
        }
        assert_eq!(h.values(), vec![6.0, 7.0, 8.0, 9.0]);
    }

    #[test]
    fn groups_merge_same_exe() {
        let p = |pid, name: &str, mem| Proc {
            pid,
            parent: None,
            name: name.into(),
            exe: String::new(),
            user: String::new(),
            mine: true,
            cpu: 0.1,
            memory: mem,
            threads: None,
            read_rate: 0.0,
            write_rate: 0.0,
            started: 0,
            bundle: None,
            watts: None,
        };
        let g = group_by_app(&[p(1, "chrome.exe", 10.0), p(2, "chrome.exe", 30.0), p(3, "Code.exe", 5.0)]);
        let chrome = g.iter().find(|g| g.name == "chrome").unwrap();
        assert_eq!(chrome.count, 2);
        assert_eq!(chrome.top_pid, 2);
        assert!((chrome.cpu - 0.2).abs() < 1e-9);
    }
}
