use crate::data::{Frame, Proc};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Once, OnceLock};
use std::time::{Duration, Instant};

pub const LIMIT_STEPS: [u64; 10] = [0, 32_000, 128_000, 512_000, 1_000_000, 2_000_000, 5_000_000, 10_000_000, 25_000_000, 50_000_000];
const DEBOUNCE: Duration = Duration::from_millis(1500);
const SAMPLE_EVERY: Duration = Duration::from_secs(2);
const KEEP_ROWS: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Debug)]
pub enum Access {
    #[default]
    Allowed,
    Internet,
    Local,
    All,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Rule {
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub exe: String,
    #[serde(default)]
    pub down: u64,
    #[serde(default)]
    pub up: u64,
    #[serde(default)]
    pub block: Access,
}

impl Rule {
    pub fn new(key: &str, name: &str, exe: &str) -> Self {
        Self { key: key.into(), name: name.into(), exe: exe.into(), down: 0, up: 0, block: Access::Allowed }
    }

    pub fn is_empty(&self) -> bool {
        self.down == 0 && self.up == 0 && self.block == Access::Allowed
    }

    pub fn limited(&self) -> bool {
        self.down > 0 || self.up > 0
    }
}

#[derive(Clone, Debug)]
pub struct Usage {
    pub key: String,
    pub name: String,
    pub exe: String,
    pub in_rate: f64,
    pub out_rate: f64,
    pub conns: usize,
    seen: Instant,
}

#[derive(Clone, Copy, Debug)]
pub struct Caps {
    pub download_limits: bool,
    pub machine: &'static str,
}

#[derive(Clone, PartialEq, Default, Debug)]
pub struct Plan {
    pub rules: Vec<Rule>,
    pub global_down: u64,
    pub global_up: u64,
}

pub struct ProcRate {
    pub pid: u32,
    pub rx: f64,
    pub tx: f64,
    pub conns: usize,
}

pub struct Sampled {
    pub rates: Vec<ProcRate>,
    pub measured: bool,
}

pub trait Backend: Send {
    fn caps(&self) -> Caps;
    fn sample(&mut self, procs: &[Proc], plan: &Plan, dt: f64) -> Sampled;
    /// Err("") means the user cancelled the permission prompt.
    fn apply(&mut self, plan: &Plan) -> Result<(), String>;
    fn clear(&mut self) -> Result<(), String>;
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Saved {
    rules: Vec<Rule>,
    global_down: u64,
    global_up: u64,
    paused: bool,
    enabled: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Job {
    TurnOn,
    TurnOff,
}

pub struct Bandwidth {
    pub rules: BTreeMap<String, Rule>,
    pub global_down: u64,
    pub global_up: u64,
    pub paused: bool,
    pub enabled: bool,
    pub installing: bool,
    pub busy: bool,
    pub last_error: Option<String>,
    pub usage: HashMap<String, Usage>,
    pub loading: bool,
    pub measured: bool,
    pub watched: usize,
    pub caps: Caps,
    pub filter: u8,
    pub query: String,
    notice: Option<(String, bool)>,
    dirty: Option<Instant>,
    applied: Option<Plan>,
    job: Option<Job>,
    frame: Option<Arc<Frame>>,
    shown: Instant,
    file: Option<PathBuf>,
}

impl Bandwidth {
    fn new(saved: Saved, caps: Caps, file: Option<PathBuf>) -> Self {
        let mut s = Self {
            rules: saved.rules.into_iter().filter(|r| !r.is_empty()).map(|r| (r.key.clone(), r)).collect(),
            global_down: saved.global_down,
            global_up: saved.global_up,
            paused: saved.paused,
            enabled: saved.enabled,
            installing: false,
            busy: false,
            last_error: None,
            usage: HashMap::new(),
            loading: true,
            measured: true,
            watched: 0,
            caps,
            filter: 0,
            query: String::new(),
            notice: None,
            dirty: None,
            applied: None,
            job: None,
            frame: None,
            shown: Instant::now(),
            file,
        };
        if !caps.download_limits {
            s.global_down = 0;
            s.rules.values_mut().for_each(|r| r.down = 0);
            s.rules.retain(|_, r| !r.is_empty());
        }
        if s.enabled {
            s.applied = Some(s.plan());
        }
        s
    }

    pub fn active_rules(&self) -> impl Iterator<Item = &Rule> {
        self.rules.values().filter(|r| !r.is_empty())
    }

    pub fn has_limits(&self) -> bool {
        self.global_down > 0 || self.global_up > 0 || self.active_rules().next().is_some()
    }

    pub fn plan(&self) -> Plan {
        self.plan_for(self.enabled)
    }

    fn plan_for(&self, enabled: bool) -> Plan {
        if self.paused || !enabled {
            return Plan::default();
        }
        Plan { rules: self.active_rules().cloned().collect(), global_down: self.global_down, global_up: self.global_up }
    }

    pub fn out_of_sync(&self) -> bool {
        self.enabled && !self.busy && self.dirty.is_none() && self.applied.as_ref() != Some(&self.plan())
    }

    pub fn take_notice(&mut self) -> Option<(String, bool)> {
        self.notice.take()
    }

    pub fn update(&mut self, key: &str, name: &str, exe: &str, change: impl FnOnce(&mut Rule)) {
        let mut r = self.rules.get(key).cloned().unwrap_or_else(|| Rule::new(key, name, exe));
        if r.exe.is_empty() {
            r.exe = exe.into();
        }
        change(&mut r);
        if r.is_empty() {
            self.rules.remove(key);
        } else {
            self.rules.insert(key.into(), r);
        }
        self.changed();
    }

    pub fn set_global(&mut self, down: u64, up: u64) {
        self.global_down = if self.caps.download_limits { down } else { 0 };
        self.global_up = up;
        self.changed();
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        self.changed();
    }

    pub fn remove_all(&mut self) {
        self.rules.clear();
        self.global_down = 0;
        self.global_up = 0;
        self.changed();
    }

    pub fn apply_now(&mut self) {
        self.dirty = Some(Instant::now() - DEBOUNCE);
    }

    pub fn turn_on(&mut self) {
        if self.job.is_none() && !self.installing {
            self.installing = true;
            self.last_error = None;
            self.job = Some(Job::TurnOn);
        }
    }

    pub fn turn_off(&mut self) {
        if self.job.is_none() {
            self.busy = true;
            self.job = Some(Job::TurnOff);
        }
    }

    fn changed(&mut self) {
        self.dirty = Some(Instant::now());
        self.save();
    }

    fn save(&self) {
        let Some(path) = &self.file else { return };
        let saved = Saved {
            rules: self.rules.values().cloned().collect(),
            global_down: self.global_down,
            global_up: self.global_up,
            paused: self.paused,
            enabled: self.enabled,
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_vec_pretty(&saved) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(tmp, path);
            }
        }
    }

    fn merge(&mut self, frame: &Frame, sampled: Sampled) {
        let mut owner: HashMap<u32, &Proc> = HashMap::new();
        for p in &frame.s.procs {
            owner.insert(p.pid, p);
        }
        let mine: std::collections::HashSet<String> = frame.s.procs.iter().filter(|p| p.mine).map(|p| p.app_name()).collect();
        let exe_of: HashMap<String, &str> = frame.groups.iter().map(|g| (g.name.clone(), g.exe.as_str())).collect();
        let mut sums: HashMap<String, (f64, f64, usize)> = HashMap::new();
        let mut watched = 0;
        for r in &sampled.rates {
            let Some(p) = owner.get(&r.pid) else { continue };
            let key = p.app_name();
            if self.rules.contains_key(&key) {
                watched += r.conns;
            }
            if !mine.contains(&key) {
                continue;
            }
            let e = sums.entry(key).or_default();
            e.0 += r.rx;
            e.1 += r.tx;
            e.2 += r.conns;
        }
        let now = Instant::now();
        self.usage.retain(|_, u| now.duration_since(u.seen) < KEEP_ROWS);
        for u in self.usage.values_mut() {
            u.in_rate = 0.0;
            u.out_rate = 0.0;
            u.conns = 0;
        }
        for (key, (rx, tx, conns)) in sums {
            let active = rx + tx > 0.0 || (!sampled.measured && conns > 0);
            if !active {
                continue;
            }
            let exe = exe_of.get(&key).map(|s| s.to_string()).unwrap_or_default();
            self.usage.insert(key.clone(), Usage { name: key.clone(), key, exe, in_rate: rx, out_rate: tx, conns, seen: now });
        }
        self.watched = watched;
        self.measured = sampled.measured;
        self.loading = false;
    }
}

static STATE: OnceLock<Mutex<Bandwidth>> = OnceLock::new();

pub fn attach(ctx: &egui::Context, frame: &Arc<Frame>) -> &'static Mutex<Bandwidth> {
    static THREAD: Once = Once::new();
    let mock = frame.source == "Mock" || !cfg!(windows);
    let st = STATE.get_or_init(|| {
        let caps = backend(mock).caps();
        if mock {
            Mutex::new(Bandwidth::new(mock::seed(), caps, None))
        } else {
            let file = dirs::config_dir().map(|d| d.join("KomtrZ").join("bandwidth.json"));
            let saved = file.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            Mutex::new(Bandwidth::new(saved, caps, file))
        }
    });
    THREAD.call_once(|| {
        let ctx = ctx.clone();
        let b = backend(mock);
        let _ = std::thread::Builder::new().name("komtr-bandwidth".into()).spawn(move || run(st, b, ctx));
    });
    let mut s = st.lock();
    s.frame = Some(frame.clone());
    s.shown = Instant::now();
    drop(s);
    st
}

fn backend(mock: bool) -> Box<dyn Backend> {
    #[cfg(windows)]
    if !mock {
        return Box::new(win::WinBackend::new());
    }
    let _ = mock;
    Box::new(mock::MockBackend::new())
}

fn run(st: &'static Mutex<Bandwidth>, mut b: Box<dyn Backend>, ctx: egui::Context) {
    let mut last_sample: Option<Instant> = None;
    loop {
        let job = st.lock().job;
        if let Some(job) = job {
            let plan = st.lock().plan_for(true);
            let result = match job {
                Job::TurnOn => b.apply(&plan),
                Job::TurnOff => b.clear(),
            };
            let mut s = st.lock();
            s.job = None;
            s.installing = false;
            s.busy = false;
            match (job, result) {
                (Job::TurnOn, Ok(())) => {
                    s.enabled = true;
                    s.applied = Some(plan);
                    s.dirty = None;
                }
                (Job::TurnOff, Ok(())) => {
                    s.enabled = false;
                    s.applied = None;
                    s.dirty = None;
                }
                (_, Err(e)) if e.is_empty() => {}
                (Job::TurnOn, Err(e)) => s.last_error = Some(e),
                (Job::TurnOff, Err(e)) => s.notice = Some((e, true)),
            }
            s.save();
            drop(s);
            ctx.request_repaint();
        }

        let pending = {
            let mut s = st.lock();
            match s.dirty {
                Some(at) if at.elapsed() >= DEBOUNCE && s.job.is_none() => {
                    s.dirty = None;
                    let plan = s.plan();
                    if s.enabled && s.applied.as_ref() != Some(&plan) {
                        s.busy = true;
                        Some(plan)
                    } else {
                        None
                    }
                }
                _ => None,
            }
        };
        if let Some(plan) = pending {
            ctx.request_repaint();
            let result = b.apply(&plan);
            let mut s = st.lock();
            s.busy = false;
            match result {
                Ok(()) => s.applied = Some(plan),
                Err(e) if e.is_empty() => s.notice = Some(("Rules were not applied".into(), true)),
                Err(e) => s.notice = Some((e, true)),
            }
            drop(s);
            ctx.request_repaint();
        }

        let work = {
            let s = st.lock();
            let visible = s.shown.elapsed() < Duration::from_secs(3);
            let due = last_sample.is_none_or(|t| t.elapsed() >= SAMPLE_EVERY);
            (visible && due).then(|| (s.frame.clone(), s.applied.clone().unwrap_or_default()))
        };
        if let Some((Some(frame), plan)) = work {
            let dt = last_sample.map(|t| t.elapsed().as_secs_f64()).unwrap_or(SAMPLE_EVERY.as_secs_f64()).max(0.1);
            last_sample = Some(Instant::now());
            let sampled = b.sample(&frame.s.procs, &plan, dt);
            st.lock().merge(&frame, sampled);
            ctx.request_repaint();
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

mod mock {
    use super::*;

    pub fn seed() -> Saved {
        let r =
            |key: &str, exe: &str, up: u64, block: Access| Rule { key: key.into(), name: key.into(), exe: exe.into(), down: 0, up, block };
        Saved {
            rules: vec![
                r("OneDrive", r"C:\Program Files\Microsoft OneDrive\OneDrive.exe", 1_000_000, Access::Allowed),
                r("Teams", r"C:\Program Files\WindowsApps\MSTeams\ms-teams.exe", 512_000, Access::Allowed),
                r("Spotify", r"C:\Users\komtr\AppData\Roaming\Spotify\Spotify.exe", 0, Access::Internet),
                r("Steam", r"C:\Program Files (x86)\Steam\steam.exe", 2_000_000, Access::Allowed),
            ],
            global_down: 0,
            global_up: 5_000_000,
            paused: false,
            enabled: true,
        }
    }

    pub struct MockBackend {
        t0: Instant,
    }

    impl MockBackend {
        pub fn new() -> Self {
            Self { t0: Instant::now() }
        }
    }

    const APPS: [(&str, f64, f64, usize); 8] = [
        ("msedge", 1_450_000.0, 62_000.0, 24),
        ("cargo", 2_600_000.0, 18_000.0, 3),
        ("Teams", 460_000.0, 720_000.0, 9),
        ("OneDrive", 22_000.0, 3_400_000.0, 4),
        ("Spotify", 320_000.0, 6_000.0, 6),
        ("Code", 9_000.0, 3_200.0, 3),
        ("SearchHost", 4_100.0, 1_300.0, 2),
        ("explorer", 0.0, 0.0, 1),
    ];

    impl Backend for MockBackend {
        fn caps(&self) -> Caps {
            Caps { download_limits: false, machine: "PC" }
        }

        fn sample(&mut self, procs: &[Proc], plan: &Plan, _dt: f64) -> Sampled {
            let t = self.t0.elapsed().as_secs_f64();
            let mut rates = vec![];
            for (i, (name, rx, tx, conns)) in APPS.iter().enumerate() {
                let Some(p) = procs.iter().find(|p| p.app_name() == *name) else { continue };
                let rule = plan.rules.iter().find(|r| r.key == *name);
                if rule.is_some_and(|r| r.block != Access::Allowed) {
                    continue;
                }
                let wave = 0.75 + 0.25 * (t * 0.7 + i as f64 * 1.3).sin();
                let mut up = tx * wave;
                let cap = rule.map(|r| r.up).filter(|u| *u > 0).or((plan.global_up > 0).then_some(plan.global_up));
                if let Some(c) = cap {
                    up = up.min(c as f64 * (0.96 + 0.03 * (t + i as f64).sin()));
                }
                rates.push(ProcRate { pid: p.pid, rx: rx * wave, tx: up, conns: *conns });
            }
            Sampled { rates, measured: true }
        }

        fn apply(&mut self, _plan: &Plan) -> Result<(), String> {
            std::thread::sleep(Duration::from_millis(500));
            Ok(())
        }

        fn clear(&mut self) -> Result<(), String> {
            std::thread::sleep(Duration::from_millis(400));
            Ok(())
        }
    }
}

#[cfg(any(windows, test))]
mod script {
    use super::{Access, Plan};

    pub const GROUP: &str = "KomtrZ";

    pub fn quote(s: &str) -> String {
        format!("'{}'", s.replace('\'', "''"))
    }

    fn file_name(exe: &str) -> &str {
        exe.rsplit(['\\', '/']).next().unwrap_or(exe)
    }

    pub fn build(plan: &Plan) -> String {
        let mut out = vec![
            "if (-not (Get-Command New-NetQosPolicy -ErrorAction SilentlyContinue)) { throw 'Policy-based QoS is not available on this edition of Windows.' }".to_string(),
            "Get-NetQosPolicy -ErrorAction SilentlyContinue | Where-Object { $_.Name -like 'KomtrZ *' } | Remove-NetQosPolicy -Confirm:$false".into(),
            format!("Get-NetFirewallRule -Group {} -ErrorAction SilentlyContinue | Remove-NetFirewallRule", quote(GROUP)),
        ];
        let qos = |name: &str, cond: &str, bytes: u64| {
            format!(
                "New-NetQosPolicy -Name {} {cond} -ThrottleRateActionBitsPerSecond {} -Confirm:$false | Out-Null",
                quote(&format!("KomtrZ {name}")),
                bytes.saturating_mul(8).max(8000)
            )
        };
        for r in &plan.rules {
            if r.up > 0 && !r.exe.is_empty() {
                out.push(qos(&format!("up {}", r.key), &format!("-AppPathNameMatchCondition {}", quote(file_name(&r.exe))), r.up));
            }
            if r.block != Access::Allowed && !r.exe.is_empty() {
                let remote = match r.block {
                    Access::Internet => "Internet",
                    Access::Local => "LocalSubnet",
                    _ => "Any",
                };
                for (dir, label) in [("Outbound", "out"), ("Inbound", "in")] {
                    out.push(format!(
                        "New-NetFirewallRule -DisplayName {} -Group {} -Program {} -Direction {dir} -Action Block -RemoteAddress {remote} | Out-Null",
                        quote(&format!("KomtrZ block {} {label}", r.key)),
                        quote(GROUP),
                        quote(&r.exe)
                    ));
                }
            }
        }
        if plan.global_up > 0 {
            out.push(qos("up all", "-IPProtocolMatchCondition Both", plan.global_up));
        }
        out.join("\n")
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn wrap(body: &str, err_file: &str) -> String {
        format!(
            "$ErrorActionPreference = 'Stop'\ntry {{\n{body}\nexit 0\n}} catch {{\n$_.Exception.Message | Out-File -Encoding utf8 -FilePath {}\nexit 1\n}}",
            quote(err_file)
        )
    }

    pub fn encode(script: &str) -> String {
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let bytes: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for c in bytes.chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                if i <= c.len() {
                    out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::collections::HashSet;
    use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HANDLE};
    use windows::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, GetPerTcp6ConnectionEStats, GetPerTcpConnectionEStats, MIB_TCP_STATE, MIB_TCP6ROW, MIB_TCP6ROW_OWNER_PID,
        MIB_TCPROW_LH, MIB_TCPROW_LH_0, MIB_TCPROW_OWNER_PID, SetPerTcp6ConnectionEStats, SetPerTcpConnectionEStats,
        TCP_ESTATS_DATA_ROD_v0, TCP_ESTATS_DATA_RW_v0, TCP_TABLE_OWNER_PID_ALL, TcpConnectionEstatsData,
    };
    use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, IN6_ADDR, IN6_ADDR_0};
    use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
    use windows::Win32::System::Threading::{GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, WaitForSingleObject};
    use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::{HSTRING, PCWSTR};

    const ESTAB: u32 = 5;

    #[derive(Clone, Copy, PartialEq, Eq, Hash)]
    struct Key {
        local: [u8; 16],
        lport: u32,
        remote: [u8; 16],
        rport: u32,
    }

    enum Row {
        V4(MIB_TCPROW_LH),
        V6(MIB_TCP6ROW),
    }

    pub struct WinBackend {
        elevated: bool,
        prev: HashMap<Key, (u64, u64)>,
        enabled: HashSet<Key>,
    }

    impl WinBackend {
        pub fn new() -> Self {
            Self { elevated: is_elevated(), prev: HashMap::new(), enabled: HashSet::new() }
        }

        fn bytes(&mut self, key: Key, row: &Row) -> Option<(u64, u64)> {
            if !self.elevated {
                return None;
            }
            let mut rod = TCP_ESTATS_DATA_ROD_v0::default();
            let rod_bytes = unsafe {
                std::slice::from_raw_parts_mut((&mut rod as *mut TCP_ESTATS_DATA_ROD_v0).cast::<u8>(), size_of::<TCP_ESTATS_DATA_ROD_v0>())
            };
            if self.enabled.insert(key) {
                let rw = TCP_ESTATS_DATA_RW_v0 { EnableCollection: 1 };
                let rw_bytes = unsafe {
                    std::slice::from_raw_parts((&rw as *const TCP_ESTATS_DATA_RW_v0).cast::<u8>(), size_of::<TCP_ESTATS_DATA_RW_v0>())
                };
                unsafe {
                    match row {
                        Row::V4(r) => SetPerTcpConnectionEStats(r, TcpConnectionEstatsData, rw_bytes, 0, 0),
                        Row::V6(r) => SetPerTcp6ConnectionEStats(r, TcpConnectionEstatsData, rw_bytes, 0, 0),
                    };
                }
            }
            let rc = unsafe {
                match row {
                    Row::V4(r) => GetPerTcpConnectionEStats(r, TcpConnectionEstatsData, None, 0, None, 0, Some(rod_bytes), 0),
                    Row::V6(r) => GetPerTcp6ConnectionEStats(r, TcpConnectionEstatsData, None, 0, None, 0, Some(rod_bytes), 0),
                }
            };
            (rc == 0).then_some((rod.DataBytesIn, rod.DataBytesOut))
        }
    }

    fn table(af: u32) -> Vec<u64> {
        let mut size = 0u32;
        unsafe { GetExtendedTcpTable(None, &mut size, false, af, TCP_TABLE_OWNER_PID_ALL, 0) };
        for _ in 0..3 {
            let mut buf = vec![0u64; (size as usize + 8192) / 8];
            size = (buf.len() * 8) as u32;
            if unsafe { GetExtendedTcpTable(Some(buf.as_mut_ptr().cast()), &mut size, false, af, TCP_TABLE_OWNER_PID_ALL, 0) } == 0 {
                return buf;
            }
        }
        vec![]
    }

    fn rows<T: Copy>(buf: &[u64]) -> Vec<T> {
        if buf.is_empty() {
            return vec![];
        }
        let n = (buf[0] & 0xFFFF_FFFF) as usize;
        let max = (buf.len() * 8).saturating_sub(4) / size_of::<T>();
        let start = unsafe { buf.as_ptr().cast::<u8>().add(4).cast::<T>() };
        (0..n.min(max)).map(|i| unsafe { start.add(i).read_unaligned() }).collect()
    }

    fn v4(a: u32) -> [u8; 16] {
        let mut out = [0u8; 16];
        out[..4].copy_from_slice(&a.to_ne_bytes());
        out
    }

    fn in6(b: [u8; 16]) -> IN6_ADDR {
        IN6_ADDR { u: IN6_ADDR_0 { Byte: b } }
    }

    impl Backend for WinBackend {
        fn caps(&self) -> Caps {
            Caps { download_limits: false, machine: "PC" }
        }

        fn sample(&mut self, _procs: &[Proc], _plan: &Plan, dt: f64) -> Sampled {
            let mut conns: Vec<(u32, Key, Row)> = vec![];
            for r in rows::<MIB_TCPROW_OWNER_PID>(&table(AF_INET.0 as u32)) {
                let loopback = (r.dwRemoteAddr & 0xFF) == 127 || r.dwRemoteAddr == 0;
                if r.dwState != ESTAB || loopback {
                    continue;
                }
                let key = Key { local: v4(r.dwLocalAddr), lport: r.dwLocalPort, remote: v4(r.dwRemoteAddr), rport: r.dwRemotePort };
                let row = MIB_TCPROW_LH {
                    Anonymous: MIB_TCPROW_LH_0 { dwState: r.dwState },
                    dwLocalAddr: r.dwLocalAddr,
                    dwLocalPort: r.dwLocalPort,
                    dwRemoteAddr: r.dwRemoteAddr,
                    dwRemotePort: r.dwRemotePort,
                };
                conns.push((r.dwOwningPid, key, Row::V4(row)));
            }
            for r in rows::<MIB_TCP6ROW_OWNER_PID>(&table(AF_INET6.0 as u32)) {
                let mut lo = [0u8; 16];
                lo[15] = 1;
                if r.dwState != ESTAB || r.ucRemoteAddr == lo || r.ucRemoteAddr == [0u8; 16] {
                    continue;
                }
                let key = Key { local: r.ucLocalAddr, lport: r.dwLocalPort, remote: r.ucRemoteAddr, rport: r.dwRemotePort };
                let row = MIB_TCP6ROW {
                    State: MIB_TCP_STATE(r.dwState as i32),
                    LocalAddr: in6(r.ucLocalAddr),
                    dwLocalScopeId: r.dwLocalScopeId,
                    dwLocalPort: r.dwLocalPort,
                    RemoteAddr: in6(r.ucRemoteAddr),
                    dwRemoteScopeId: r.dwRemoteScopeId,
                    dwRemotePort: r.dwRemotePort,
                };
                conns.push((r.dwOwningPid, key, Row::V6(row)));
            }
            let mut per: HashMap<u32, ProcRate> = HashMap::new();
            let mut next = HashMap::new();
            for (pid, key, row) in &conns {
                let e = per.entry(*pid).or_insert(ProcRate { pid: *pid, rx: 0.0, tx: 0.0, conns: 0 });
                e.conns += 1;
                if let Some((rx, tx)) = self.bytes(*key, row) {
                    if let Some((prx, ptx)) = self.prev.get(key) {
                        e.rx += rx.saturating_sub(*prx) as f64 / dt;
                        e.tx += tx.saturating_sub(*ptx) as f64 / dt;
                    }
                    next.insert(*key, (rx, tx));
                }
            }
            let alive: HashSet<Key> = conns.iter().map(|c| c.1).collect();
            self.enabled.retain(|k| alive.contains(k));
            self.prev = next;
            Sampled { rates: per.into_values().collect(), measured: self.elevated }
        }

        fn apply(&mut self, plan: &Plan) -> Result<(), String> {
            run_elevated(&script::build(plan))
        }

        fn clear(&mut self) -> Result<(), String> {
            run_elevated(&script::build(&Plan::default()))
        }
    }

    fn is_elevated() -> bool {
        unsafe {
            let mut token = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
                return false;
            }
            let mut e = TOKEN_ELEVATION::default();
            let mut len = 0u32;
            let ok = GetTokenInformation(
                token,
                TokenElevation,
                Some((&mut e as *mut TOKEN_ELEVATION).cast()),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(token);
            ok && e.TokenIsElevated != 0
        }
    }

    fn run_elevated(body: &str) -> Result<(), String> {
        let dir = dirs::config_dir().map(|d| d.join("KomtrZ")).unwrap_or_else(std::env::temp_dir);
        let _ = std::fs::create_dir_all(&dir);
        let err_file = dir.join("bandwidth-error.txt");
        let _ = std::fs::remove_file(&err_file);
        let encoded = script::encode(&script::wrap(body, &err_file.to_string_lossy()));
        let params =
            HSTRING::from(format!("-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -EncodedCommand {encoded}"));
        let verb = HSTRING::from("runas");
        let file = HSTRING::from("powershell.exe");
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(params.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
            return Err(if e.code() == ERROR_CANCELLED.to_hresult() { String::new() } else { e.message() });
        }
        if info.hProcess.is_invalid() {
            return Err("Windows did not start PowerShell.".into());
        }
        let mut code = 1u32;
        unsafe {
            WaitForSingleObject(info.hProcess, 120_000);
            let _ = GetExitCodeProcess(info.hProcess, &mut code);
            let _ = CloseHandle(info.hProcess);
        }
        if code == 0 {
            return Ok(());
        }
        let msg = std::fs::read_to_string(&err_file).map(|s| s.trim_start_matches('\u{feff}').trim().to_string()).unwrap_or_default();
        Err(if msg.is_empty() { "Windows could not apply the bandwidth rules.".into() } else { msg })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_powershell_encoding() {
        assert_eq!(script::encode("ab"), "YQBiAA==");
        assert_eq!(script::encode("abc"), "YQBiAGMA");
    }

    #[test]
    fn script_quotes_and_limits() {
        let mut r = Rule::new("O'Neil", "O'Neil", r"C:\Apps\O'Neil.exe");
        r.up = 1_000_000;
        r.block = Access::Local;
        let s = script::build(&Plan { rules: vec![r], global_down: 0, global_up: 128_000 });
        assert!(s.contains("-AppPathNameMatchCondition 'O''Neil.exe' -ThrottleRateActionBitsPerSecond 8000000"));
        assert!(s.contains("-Program 'C:\\Apps\\O''Neil.exe' -Direction Outbound -Action Block -RemoteAddress LocalSubnet"));
        assert!(s.contains("'KomtrZ up all' -IPProtocolMatchCondition Both -ThrottleRateActionBitsPerSecond 1024000"));
    }

    #[test]
    fn empty_rules_are_dropped() {
        let mut b = Bandwidth::new(Saved::default(), Caps { download_limits: false, machine: "PC" }, None);
        b.update("Code", "Code", "Code.exe", |r| r.up = 32_000);
        assert_eq!(b.active_rules().count(), 1);
        b.update("Code", "Code", "Code.exe", |r| r.up = 0);
        assert_eq!(b.rules.len(), 0);
        assert!(!b.has_limits());
    }
}
