use parking_lot::Mutex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufReader, BufWriter, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub type Res<T> = Result<T, String>;
pub const CANCELLED: &str = "Cancelled";

#[derive(Clone, PartialEq, Debug)]
pub enum Bridge {
    Starting,
    Ready,
    Missing,
    Failed(String),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Status {
    Disconnected,
    Connecting,
    Authorize,
    Unlock,
    Ready,
    Failed(String),
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Storage {
    pub name: String,
    pub total: u64,
    pub free: u64,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Device {
    pub name: String,
    pub mode: String,
    pub android: Option<String>,
    pub battery: Option<u8>,
    pub storages: Vec<Storage>,
    pub model: Option<String>,
    pub model_code: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub serial: String,
    pub status: Status,
    pub device: Device,
    misses: u32,
    attaching: bool,
    refreshing: bool,
    refreshed: Option<Instant>,
    gone_at: Option<Instant>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: i64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Upload,
    Download,
    Copy,
    Move,
    Delete,
}

#[derive(Clone, PartialEq, Debug)]
pub enum TState {
    Waiting,
    Running,
    Done,
    Failed(String),
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct Transfer {
    pub id: u64,
    pub kind: Kind,
    pub title: String,
    pub total: u64,
    pub done: u64,
    pub state: TState,
    pub speed: f64,
}

impl Transfer {
    pub fn fraction(&self) -> f64 {
        if self.total > 0 {
            (self.done as f64 / self.total as f64).min(1.0)
        } else if self.state == TState::Done {
            1.0
        } else {
            0.0
        }
    }

    pub fn active(&self) -> bool {
        matches!(self.state, TState::Waiting | TState::Running)
    }
}

#[derive(Clone)]
pub struct Snapshot {
    pub bridge: Bridge,
    pub sessions: Vec<Session>,
    pub transfers: Vec<Transfer>,
    pub revision: u64,
}

// ---------- virtual paths ----------

pub mod rpath {
    pub fn normalize(p: &str) -> String {
        let mut out: Vec<&str> = vec![];
        for part in p.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    out.pop();
                }
                x => out.push(x),
            }
        }
        format!("/{}", out.join("/"))
    }

    pub fn components(p: &str) -> Vec<String> {
        normalize(p).split('/').filter(|s| !s.is_empty()).map(String::from).collect()
    }

    pub fn parent(p: &str) -> String {
        let mut c = components(p);
        c.pop();
        format!("/{}", c.join("/"))
    }

    pub fn name(p: &str) -> String {
        components(p).pop().unwrap_or_default()
    }

    pub fn join(a: &str, b: &str) -> String {
        normalize(&format!("{a}/{b}"))
    }
}

// ---------- backend interface ----------

struct Found {
    serial: String,
    state: String,
    model: String,
}

enum ScanError {
    Missing,
    Failed(String),
}

struct RawEntry {
    name: String,
    is_dir: bool,
    size: u64,
    mtime: i64,
}

enum Op {
    Mkdir(String),
    Delete(String),
    Move(String, String),
    Copy(String, String),
}

type Progress<'a> = &'a mut dyn FnMut(u64) -> bool;

trait Backend: Send + Sync {
    fn name(&self) -> &'static str;
    fn scan(&self) -> Result<Vec<Found>, ScanError>;
    fn attach(&self, serial: &str, hint: &str) -> Res<Device>;
    fn refresh(&self, serial: &str, d: &mut Device);
    fn roots(&self, serial: &str) -> Res<Vec<(String, String)>>;
    fn list(&self, serial: &str, dir: &str) -> Res<Vec<RawEntry>>;
    fn pull(&self, serial: &str, path: &str, sink: &mut dyn Write, progress: Progress) -> Res<()>;
    fn push(&self, serial: &str, path: &str, src: &mut dyn Read, mtime: i64, progress: Progress) -> Res<()>;
    fn run(&self, serial: &str, op: Op) -> Res<()>;
    fn forget(&self, _serial: &str) {}
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn launched() -> i64 {
    static L: OnceLock<i64> = OnceLock::new();
    *L.get_or_init(now_secs)
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn pretty_model(s: &str) -> String {
    s.replace('_', " ")
}

fn marketing(manufacturer: &str, model: &str, declared: Option<&str>) -> String {
    const SAMSUNG: &[(&str, &str)] = &[
        ("SM-F700", "Galaxy Z Flip"),
        ("SM-F707", "Galaxy Z Flip 5G"),
        ("SM-F711", "Galaxy Z Flip3 5G"),
        ("SM-F721", "Galaxy Z Flip4"),
        ("SM-F731", "Galaxy Z Flip5"),
        ("SM-F741", "Galaxy Z Flip6"),
        ("SM-F761", "Galaxy Z Flip7"),
        ("SM-F766", "Galaxy Z Flip7 FE"),
        ("SM-F900", "Galaxy Fold"),
        ("SM-F907", "Galaxy Fold 5G"),
        ("SM-F916", "Galaxy Z Fold2 5G"),
        ("SM-F926", "Galaxy Z Fold3 5G"),
        ("SM-F936", "Galaxy Z Fold4"),
        ("SM-F946", "Galaxy Z Fold5"),
        ("SM-F956", "Galaxy Z Fold6"),
        ("SM-F966", "Galaxy Z Fold7"),
        ("SM-G980", "Galaxy S20"),
        ("SM-G981", "Galaxy S20 5G"),
        ("SM-G985", "Galaxy S20+"),
        ("SM-G986", "Galaxy S20+ 5G"),
        ("SM-G988", "Galaxy S20 Ultra"),
        ("SM-G780", "Galaxy S20 FE"),
        ("SM-G781", "Galaxy S20 FE 5G"),
        ("SM-G991", "Galaxy S21"),
        ("SM-G996", "Galaxy S21+"),
        ("SM-G998", "Galaxy S21 Ultra"),
        ("SM-G990", "Galaxy S21 FE"),
        ("SM-S901", "Galaxy S22"),
        ("SM-S906", "Galaxy S22+"),
        ("SM-S908", "Galaxy S22 Ultra"),
        ("SM-S911", "Galaxy S23"),
        ("SM-S916", "Galaxy S23+"),
        ("SM-S918", "Galaxy S23 Ultra"),
        ("SM-S711", "Galaxy S23 FE"),
        ("SM-S921", "Galaxy S24"),
        ("SM-S926", "Galaxy S24+"),
        ("SM-S928", "Galaxy S24 Ultra"),
        ("SM-S721", "Galaxy S24 FE"),
        ("SM-S931", "Galaxy S25"),
        ("SM-S936", "Galaxy S25+"),
        ("SM-S938", "Galaxy S25 Ultra"),
        ("SM-S937", "Galaxy S25 Edge"),
        ("SM-S731", "Galaxy S25 FE"),
        ("SM-N970", "Galaxy Note10"),
        ("SM-N975", "Galaxy Note10+"),
        ("SM-N770", "Galaxy Note10 Lite"),
        ("SM-N980", "Galaxy Note20"),
        ("SM-N981", "Galaxy Note20 5G"),
        ("SM-N985", "Galaxy Note20 Ultra"),
        ("SM-N986", "Galaxy Note20 Ultra 5G"),
        ("SM-A515", "Galaxy A51"),
        ("SM-A525", "Galaxy A52"),
        ("SM-A526", "Galaxy A52 5G"),
        ("SM-A528", "Galaxy A52s 5G"),
        ("SM-A536", "Galaxy A53 5G"),
        ("SM-A546", "Galaxy A54 5G"),
        ("SM-A556", "Galaxy A55 5G"),
        ("SM-A566", "Galaxy A56 5G"),
        ("SM-A715", "Galaxy A71"),
        ("SM-A725", "Galaxy A72"),
        ("SM-A325", "Galaxy A32"),
        ("SM-A336", "Galaxy A33 5G"),
        ("SM-A346", "Galaxy A34 5G"),
        ("SM-A356", "Galaxy A35 5G"),
        ("SM-A366", "Galaxy A36 5G"),
        ("SM-A235", "Galaxy A23"),
        ("SM-A245", "Galaxy A24"),
        ("SM-A256", "Galaxy A25 5G"),
        ("SM-A266", "Galaxy A26 5G"),
        ("SM-A135", "Galaxy A13"),
        ("SM-A145", "Galaxy A14"),
        ("SM-A146", "Galaxy A14 5G"),
        ("SM-A155", "Galaxy A15"),
        ("SM-A156", "Galaxy A15 5G"),
        ("SM-A165", "Galaxy A16"),
        ("SM-A166", "Galaxy A16 5G"),
        ("SM-A055", "Galaxy A05"),
        ("SM-A057", "Galaxy A05s"),
        ("SM-A065", "Galaxy A06"),
        ("SM-M", "Galaxy M"),
        ("SM-X", "Galaxy Tab"),
        ("SM-T", "Galaxy Tab"),
        ("SM-P", "Galaxy Tab"),
    ];
    let mut maker = manufacturer.chars();
    let maker = maker.next().map(|c| c.to_uppercase().collect::<String>() + maker.as_str()).unwrap_or_default();
    if let Some(d) = declared.filter(|d| !d.is_empty()) {
        return if d.to_lowercase().starts_with(&manufacturer.to_lowercase()) { d.to_string() } else { format!("{maker} {d}") };
    }
    let upper = model.to_uppercase();
    if upper.starts_with("SM-")
        && let Some((_, name)) = SAMSUNG.iter().find(|(k, _)| upper.starts_with(k))
    {
        return format!("Samsung {name}");
    }
    if maker.is_empty() || model.to_lowercase().starts_with(&manufacturer.to_lowercase()) {
        return model.to_string();
    }
    format!("{maker} {model}")
}

// ---------- adb backend ----------

struct Adb {
    exe: Mutex<Option<PathBuf>>,
    features: Mutex<HashMap<String, HashSet<String>>>,
}

fn adb_name() -> &'static str {
    if cfg!(windows) { "adb.exe" } else { "adb" }
}

fn find_adb() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("KOMTR_ADB").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(p);
    }
    let name = adb_name();
    let mut dirs: Vec<PathBuf> = vec![];
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        dirs.push(d.join("platform-tools"));
        dirs.push(d);
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(v) = std::env::var_os(var) {
            dirs.push(PathBuf::from(v).join("platform-tools"));
        }
    }
    if cfg!(windows) {
        if let Some(v) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(PathBuf::from(v).join("Android").join("Sdk").join("platform-tools"));
        }
        dirs.push(PathBuf::from(r"C:\platform-tools"));
        dirs.push(PathBuf::from(r"C:\Android\platform-tools"));
    } else if let Some(h) = dirs::home_dir() {
        dirs.push(h.join("Library/Android/sdk/platform-tools"));
        dirs.push(h.join("Android/Sdk/platform-tools"));
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
        dirs.push(PathBuf::from("/usr/local/bin"));
    }
    dirs.into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

fn server_port() -> u16 {
    std::env::var("ANDROID_ADB_SERVER_PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(5037)
}

struct Sock {
    w: TcpStream,
    r: BufReader<TcpStream>,
}

impl Sock {
    fn connect() -> Res<Self> {
        let addr = SocketAddr::from(([127, 0, 0, 1], server_port()));
        let s = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|e| format!("adb server: {e}"))?;
        let _ = s.set_read_timeout(Some(Duration::from_secs(60)));
        let _ = s.set_write_timeout(Some(Duration::from_secs(60)));
        let _ = s.set_nodelay(true);
        let r = BufReader::with_capacity(256 * 1024, s.try_clone().map_err(|e| e.to_string())?);
        Ok(Self { w: s, r })
    }

    fn exact(&mut self, n: usize) -> Res<Vec<u8>> {
        let mut b = vec![0u8; n];
        self.r.read_exact(&mut b).map_err(|e| {
            if e.kind() == std::io::ErrorKind::UnexpectedEof { "The phone closed the connection.".to_string() } else { e.to_string() }
        })?;
        Ok(b)
    }

    fn hex_len(&mut self) -> Res<usize> {
        let b = self.exact(4)?;
        usize::from_str_radix(&String::from_utf8_lossy(&b), 16).map_err(|_| "Unexpected answer from adb.".to_string())
    }

    fn request(&mut self, req: &str) -> Res<()> {
        self.w.write_all(format!("{:04x}{req}", req.len()).as_bytes()).map_err(|e| e.to_string())?;
        match &self.exact(4)?[..] {
            b"OKAY" => Ok(()),
            b"FAIL" => {
                let n = self.hex_len()?;
                Err(String::from_utf8_lossy(&self.exact(n)?).into_owned())
            }
            _ => Err("Unexpected answer from adb.".into()),
        }
    }

    fn u32(&mut self) -> Res<u32> {
        let b = self.exact(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn fail(&mut self) -> Res<String> {
        let n = self.u32()? as usize;
        Ok(String::from_utf8_lossy(&self.exact(n)?).into_owned())
    }

    fn sync_req(&mut self, id: &[u8; 4], payload: &[u8]) -> Res<()> {
        let mut d = Vec::with_capacity(8 + payload.len());
        d.extend_from_slice(id);
        d.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        d.extend_from_slice(payload);
        self.w.write_all(&d).map_err(|e| e.to_string())
    }

    fn quit(mut self) {
        let _ = self.sync_req(b"QUIT", &[]);
    }
}

fn le64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap_or([0; 8]))
}

fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap_or([0; 4]))
}

impl Adb {
    fn new() -> Self {
        Self { exe: Mutex::new(None), features: Mutex::new(HashMap::new()) }
    }

    fn query(req: &str) -> Res<String> {
        let mut s = Sock::connect()?;
        s.request(req)?;
        let n = s.hex_len()?;
        Ok(String::from_utf8_lossy(&s.exact(n)?).into_owned())
    }

    fn open(serial: &str, service: &str) -> Res<Sock> {
        let mut s = Sock::connect()?;
        s.request(&format!("host:transport:{serial}"))?;
        s.request(service)?;
        Ok(s)
    }

    fn start_server(&self) -> Result<(), ScanError> {
        let exe = {
            let mut g = self.exe.lock();
            if g.as_ref().is_none_or(|p| !p.is_file()) {
                *g = find_adb();
            }
            g.clone()
        };
        let Some(exe) = exe else { return Err(ScanError::Missing) };
        let mut cmd = Command::new(exe);
        cmd.arg("start-server").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let mut child = hidden(&mut cmd).spawn().map_err(|e| ScanError::Failed(format!("Couldn't run adb: {e}")))?;
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match child.try_wait() {
                Ok(Some(_)) => return Ok(()),
                Ok(None) if Instant::now() > deadline => {
                    let _ = child.kill();
                    return Err(ScanError::Failed("adb did not start in time.".into()));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(e) => return Err(ScanError::Failed(e.to_string())),
            }
        }
    }

    fn shell(&self, serial: &str, cmd: &str) -> Res<String> {
        let mut s = Self::open(serial, &format!("shell:{cmd}"))?;
        let mut out = vec![];
        s.r.read_to_end(&mut out).map_err(|e| e.to_string())?;
        Ok(String::from_utf8_lossy(&out).replace('\r', ""))
    }

    fn has(&self, serial: &str, feature: &str) -> bool {
        let mut f = self.features.lock();
        let set = f.entry(serial.to_string()).or_insert_with(|| {
            Self::query(&format!("host-serial:{serial}:features"))
                .map(|s| s.trim().split(',').map(String::from).collect())
                .unwrap_or_default()
        });
        set.contains(feature)
    }

    fn storages(&self, serial: &str) -> Vec<Storage> {
        let Ok(roots) = self.roots(serial) else { return vec![] };
        let cmd: Vec<String> = roots.iter().map(|(_, p)| format!("echo \"@ $(df -k {} 2>/dev/null | tail -n 1)\"", quote(p))).collect();
        let out = self.shell(serial, &cmd.join("; ")).unwrap_or_default();
        let lines: Vec<&str> = out.lines().filter(|l| l.starts_with('@')).collect();
        roots
            .iter()
            .enumerate()
            .map(|(i, (name, _))| {
                let cols: Vec<&str> = lines.get(i).map(|l| l.split_whitespace().collect()).unwrap_or_default();
                let num = |k: usize| cols.get(k).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) * 1024;
                Storage { name: name.clone(), total: num(2), free: num(4) }
            })
            .collect()
    }
}

impl Backend for Adb {
    fn name(&self) -> &'static str {
        "adb"
    }

    fn scan(&self) -> Result<Vec<Found>, ScanError> {
        let out = match Self::query("host:devices-l") {
            Ok(o) => o,
            Err(_) => {
                self.start_server()?;
                Self::query("host:devices-l").map_err(ScanError::Failed)?
            }
        };
        Ok(out
            .lines()
            .filter_map(|line| {
                let cols: Vec<&str> = line.split_whitespace().collect();
                if cols.len() < 2 {
                    return None;
                }
                let state = if cols[1] == "no" { "no permissions" } else { cols[1] };
                let model = cols.iter().find_map(|c| c.strip_prefix("model:")).map(pretty_model).unwrap_or_else(|| cols[0].to_string());
                Some(Found { serial: cols[0].to_string(), state: state.to_string(), model })
            })
            .collect())
    }

    fn attach(&self, serial: &str, hint: &str) -> Res<Device> {
        self.features.lock().remove(serial);
        let props = self.shell(
            serial,
            "echo \"m=$(getprop ro.product.manufacturer)\"; echo \"o=$(getprop ro.product.model)\"; \
             echo \"a=$(getprop ro.product.marketname)\"; echo \"b=$(getprop ro.product.vendor.marketname)\"; \
             echo \"c=$(getprop ro.config.marketing_name)\"; echo \"v=$(getprop ro.build.version.release)\"; \
             echo \"n=$(settings get global device_name 2>/dev/null)\"; echo \"l=$(dumpsys battery 2>/dev/null | grep level | head -n 1)\"",
        )?;
        let kv: HashMap<&str, &str> = props.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k, v.trim())).collect();
        let get = |k: &str| kv.get(k).copied().filter(|v| !v.is_empty() && *v != "null").map(String::from);
        let manufacturer = get("m").unwrap_or_default();
        let code = get("o").unwrap_or_default();
        let declared = get("a").or_else(|| get("b")).or_else(|| get("c"));
        let model = marketing(&manufacturer, &code, declared.as_deref());
        let display = get("n").unwrap_or_else(|| if code.is_empty() { hint.to_string() } else { model.clone() });
        let battery = get("l").and_then(|l| l.rsplit(':').next().and_then(|v| v.trim().parse::<u8>().ok()));
        Ok(Device {
            storages: self.storages(serial),
            model: (model != display).then_some(model),
            model_code: (!code.is_empty()).then_some(code),
            name: display,
            mode: "ADB".into(),
            android: get("v"),
            battery,
        })
    }

    fn refresh(&self, serial: &str, d: &mut Device) {
        let st = self.storages(serial);
        if !st.is_empty() {
            d.storages = st;
        }
        if let Ok(out) = self.shell(serial, "dumpsys battery | grep level | head -n 1")
            && let Some(v) = out.rsplit(':').next().and_then(|v| v.trim().parse::<u8>().ok())
        {
            d.battery = Some(v);
        }
    }

    fn roots(&self, serial: &str) -> Res<Vec<(String, String)>> {
        let mut map = vec![("Internal storage".to_string(), "/sdcard".to_string())];
        if let Ok(out) = self.shell(serial, "ls -1 /storage") {
            for name in out.lines().map(str::trim).filter(|n| !n.is_empty()) {
                if name == "emulated" || name == "self" || name.starts_with("ls:") || name.contains(' ') {
                    continue;
                }
                map.push((format!("SD card {name}"), format!("/storage/{name}")));
            }
        }
        Ok(map)
    }

    fn list(&self, serial: &str, dir: &str) -> Res<Vec<RawEntry>> {
        let v2 = self.has(serial, "ls_v2");
        let mut s = Self::open(serial, "sync:")?;
        s.sync_req(if v2 { b"LIS2" } else { b"LIST" }, format!("{}/", dir.trim_end_matches('/')).as_bytes())?;
        let mut out = vec![];
        loop {
            let id = s.exact(4)?;
            if v2 {
                let body = s.exact(72)?;
                if &id[..] == b"DONE" {
                    break;
                }
                if &id[..] != b"DNT2" {
                    return Err("Unexpected answer from the phone.".into());
                }
                let name = String::from_utf8_lossy(&s.exact(le32(&body, 68) as usize)?).into_owned();
                if le32(&body, 0) != 0 || name == "." || name == ".." {
                    continue;
                }
                let mode = le32(&body, 20);
                out.push(RawEntry { name, is_dir: mode & 0o170000 == 0o040000, size: le64(&body, 36), mtime: le64(&body, 52) as i64 });
            } else {
                let body = s.exact(16)?;
                if &id[..] == b"DONE" {
                    break;
                }
                if &id[..] != b"DENT" {
                    return Err("Unexpected answer from the phone.".into());
                }
                let name = String::from_utf8_lossy(&s.exact(le32(&body, 12) as usize)?).into_owned();
                if name == "." || name == ".." {
                    continue;
                }
                let mode = le32(&body, 0);
                out.push(RawEntry { name, is_dir: mode & 0o170000 == 0o040000, size: le32(&body, 4) as u64, mtime: le32(&body, 8) as i64 });
            }
        }
        s.quit();
        Ok(out)
    }

    fn pull(&self, serial: &str, path: &str, sink: &mut dyn Write, progress: Progress) -> Res<()> {
        let mut s = Self::open(serial, "sync:")?;
        s.sync_req(b"RECV", path.as_bytes())?;
        let mut total = 0u64;
        loop {
            let id = s.exact(4)?;
            match &id[..] {
                b"DATA" => {
                    let n = s.u32()? as usize;
                    let chunk = s.exact(n)?;
                    sink.write_all(&chunk).map_err(|e| e.to_string())?;
                    total += n as u64;
                    if !progress(total) {
                        return Err(CANCELLED.into());
                    }
                }
                b"DONE" => {
                    s.exact(4)?;
                    s.quit();
                    return Ok(());
                }
                b"FAIL" => return Err(s.fail()?),
                _ => return Err("Unexpected answer from the phone.".into()),
            }
        }
    }

    fn push(&self, serial: &str, path: &str, src: &mut dyn Read, mtime: i64, progress: Progress) -> Res<()> {
        let mut s = Self::open(serial, "sync:")?;
        s.sync_req(b"SEND", format!("{path},{}", 0o100644).as_bytes())?;
        let mut total = 0u64;
        let mut buf = vec![0u8; 64 * 1024];
        let mut batch: Vec<u8> = Vec::with_capacity(600 * 1024);
        loop {
            let n = src.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            batch.extend_from_slice(b"DATA");
            batch.extend_from_slice(&(n as u32).to_le_bytes());
            batch.extend_from_slice(&buf[..n]);
            total += n as u64;
            if batch.len() >= 512 * 1024 {
                s.w.write_all(&batch).map_err(|e| e.to_string())?;
                batch.clear();
                if !progress(total) {
                    return Err(CANCELLED.into());
                }
            }
        }
        batch.extend_from_slice(b"DONE");
        batch.extend_from_slice(&(mtime.max(0) as u32).to_le_bytes());
        s.w.write_all(&batch).map_err(|e| e.to_string())?;
        progress(total);
        match &s.exact(4)?[..] {
            b"OKAY" => {
                s.exact(4)?;
                s.quit();
                Ok(())
            }
            b"FAIL" => Err(s.fail()?),
            _ => Err("Unexpected answer from the phone.".into()),
        }
    }

    fn run(&self, serial: &str, op: Op) -> Res<()> {
        let cmd = match op {
            Op::Mkdir(p) => format!("mkdir -p {}", quote(&p)),
            Op::Delete(p) => format!("rm -rf {}", quote(&p)),
            Op::Move(a, b) => format!("mv -f {} {}", quote(&a), quote(&b)),
            Op::Copy(a, b) => format!("cp -rf {} {}", quote(&a), quote(&b)),
        };
        let out = self.shell(serial, &format!("{cmd} 2>&1; echo __rc=$?"))?;
        let Some(i) = out.rfind("__rc=") else { return Err(out.trim().to_string()) };
        let code = out[i + 5..].trim();
        if code == "0" {
            return Ok(());
        }
        let msg = out[..i].trim();
        Err(if msg.is_empty() { format!("exit {code}") } else { msg.to_string() })
    }

    fn forget(&self, serial: &str) {
        self.features.lock().remove(serial);
    }
}

// ---------- mock backend ----------

#[derive(Clone)]
struct Node {
    is_dir: bool,
    size: u64,
    mtime: i64,
}

struct Mock {
    mode: String,
    tree: Mutex<BTreeMap<String, Node>>,
}

impl Mock {
    fn new(mode: String) -> Self {
        let mut t = BTreeMap::new();
        let base = launched() - 86_400;
        let mut seed = 0x2545_f491u64;
        let mut rnd = move |lo: u64, hi: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            lo + seed % (hi - lo).max(1)
        };
        let dir = |t: &mut BTreeMap<String, Node>, p: &str, age: i64| {
            t.insert(p.to_string(), Node { is_dir: true, size: 0, mtime: base - age });
        };
        for (p, age) in [
            ("/sdcard", 0),
            ("/sdcard/Alarms", 400 * 86_400),
            ("/sdcard/Android", 400 * 86_400),
            ("/sdcard/Android/data", 2 * 86_400),
            ("/sdcard/Android/media", 9 * 86_400),
            ("/sdcard/Android/obb", 60 * 86_400),
            ("/sdcard/Audiobooks", 400 * 86_400),
            ("/sdcard/DCIM", 3600),
            ("/sdcard/DCIM/Camera", 3600),
            ("/sdcard/DCIM/Screenshots", 5 * 3600),
            ("/sdcard/Documents", 3 * 86_400),
            ("/sdcard/Documents/Receipts", 12 * 86_400),
            ("/sdcard/Download", 7200),
            ("/sdcard/Movies", 20 * 86_400),
            ("/sdcard/Music", 30 * 86_400),
            ("/sdcard/Music/Nils Frahm - All Melody", 30 * 86_400),
            ("/sdcard/Notifications", 400 * 86_400),
            ("/sdcard/Pictures", 6 * 86_400),
            ("/sdcard/Pictures/Instagram", 6 * 86_400),
            ("/sdcard/Podcasts", 400 * 86_400),
            ("/sdcard/Recordings", 14 * 86_400),
            ("/sdcard/Ringtones", 400 * 86_400),
            ("/storage/3A21-1F05", 50 * 86_400),
            ("/storage/3A21-1F05/DCIM", 50 * 86_400),
            ("/storage/3A21-1F05/Movies", 80 * 86_400),
        ] {
            dir(&mut t, p, age);
        }
        let file = |t: &mut BTreeMap<String, Node>, p: String, size: u64, age: i64| {
            t.insert(p, Node { is_dir: false, size, mtime: base - age });
        };
        for i in 0..28 {
            let age = 3600 + i as i64 * 9 * 3600 + rnd(0, 3000) as i64;
            let stamp = 20261214 - (i / 3) as u64;
            if i % 7 == 3 {
                file(
                    &mut t,
                    format!("/sdcard/DCIM/Camera/PXL_{stamp}_{:06}{:03}.TS.mp4", 101530 + i * 731, i * 37 % 1000),
                    rnd(48, 420) << 20,
                    age,
                );
            } else {
                file(
                    &mut t,
                    format!("/sdcard/DCIM/Camera/PXL_{stamp}_{:06}{:03}.jpg", 93012 + i * 1117, i * 53 % 1000),
                    rnd(2_400, 6_800) << 10,
                    age,
                );
            }
        }
        for i in 0..6 {
            file(
                &mut t,
                format!("/sdcard/DCIM/Screenshots/Screenshot_202612{:02}-{:06}.png", 14 - i, 81244 + i * 5311),
                rnd(180, 1_400) << 10,
                5 * 3600 + i as i64 * 86_400,
            );
        }
        for (n, s, age) in [
            ("Boarding pass HAN-SGN.pdf", 214_000, 7200),
            ("komtr-1.1.2.apk", 18_400_000, 3 * 86_400),
            ("Quarterly report.xlsx", 92_300, 4 * 86_400),
            ("wallpaper-ridge.jpg", 3_900_000, 6 * 86_400),
            ("podcast-ep-212.mp3", 61_200_000, 9 * 86_400),
            ("photos-trip.zip", 412_000_000, 11 * 86_400),
            ("invoice_10422.pdf", 88_100, 13 * 86_400),
        ] {
            file(&mut t, format!("/sdcard/Download/{n}"), s, age);
        }
        for (n, s, age) in [
            ("Lease agreement.pdf", 1_240_000, 3 * 86_400),
            ("Notes.txt", 4_200, 5 * 86_400),
            ("Resume 2026.docx", 64_000, 40 * 86_400),
            ("Receipts/grocery-1203.jpg", 1_100_000, 12 * 86_400),
            ("Receipts/pharmacy-1129.jpg", 980_000, 16 * 86_400),
        ] {
            file(&mut t, format!("/sdcard/Documents/{n}"), s, age);
        }
        for (i, n) in ["The Whole Universe Wants to Be Touched", "Sunson", "A Place", "My Friend the Forest", "Human Range", "Momentum"]
            .iter()
            .enumerate()
        {
            file(&mut t, format!("/sdcard/Music/Nils Frahm - All Melody/{:02} {n}.flac", i + 1), rnd(28_000, 61_000) << 10, 30 * 86_400);
        }
        file(&mut t, "/sdcard/Movies/Timelapse sunset.mp4".into(), 734_000_000, 20 * 86_400);
        file(&mut t, "/sdcard/Recordings/Meeting 12-01.m4a".into(), 18_700_000, 14 * 86_400);
        file(&mut t, "/sdcard/Pictures/Instagram/IMG_20261209_184411.jpg".into(), 2_300_000, 6 * 86_400);
        file(&mut t, "/sdcard/.thumbnails".into(), 0, 1);
        file(&mut t, "/storage/3A21-1F05/Movies/Holiday 2025.mkv".into(), 2_400_000_000, 80 * 86_400);
        for i in 0..4 {
            file(&mut t, format!("/storage/3A21-1F05/DCIM/IMG_2025080{}_1{}2210.jpg", i + 1, i), rnd(3_000, 7_000) << 10, 50 * 86_400);
        }
        Self { mode, tree: Mutex::new(t) }
    }

    fn children(&self, dir: &str) -> Vec<(String, Node)> {
        let prefix = format!("{}/", dir.trim_end_matches('/'));
        self.tree
            .lock()
            .range(prefix.clone()..)
            .take_while(|(k, _)| k.starts_with(&prefix))
            .filter(|(k, _)| !k[prefix.len()..].contains('/'))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }
}

impl Backend for Mock {
    fn name(&self) -> &'static str {
        "mock"
    }

    fn scan(&self) -> Result<Vec<Found>, ScanError> {
        let one = |state: &str| Ok(vec![Found { serial: "38231FDJH008WL".into(), state: state.into(), model: "Pixel 8 Pro".into() }]);
        match self.mode.as_str() {
            "noadb" => Err(ScanError::Missing),
            "none" => Ok(vec![]),
            "authorize" => one("unauthorized"),
            "connecting" => one("offline"),
            "two" => Ok(vec![
                Found { serial: "38231FDJH008WL".into(), state: "device".into(), model: "Pixel 8 Pro".into() },
                Found { serial: "R5CX21ABCDE".into(), state: "device".into(), model: "SM S928B".into() },
            ]),
            _ => one("device"),
        }
    }

    fn attach(&self, serial: &str, _hint: &str) -> Res<Device> {
        std::thread::sleep(Duration::from_millis(60));
        match self.mode.as_str() {
            "failed" => return Err("The phone did not answer in time.".into()),
            "unlock" => {
                return Ok(Device {
                    name: "Google Pixel 8 Pro".into(),
                    mode: "MTP".into(),
                    model_code: Some("Pixel 8 Pro".into()),
                    ..Default::default()
                });
            }
            _ => {}
        }
        let mut d = if serial.starts_with('R') {
            Device {
                name: "Galaxy S24 Ultra".into(),
                mode: "ADB".into(),
                android: Some("15".into()),
                battery: Some(18),
                model: Some("Samsung Galaxy S24 Ultra".into()),
                model_code: Some("SM-S928B".into()),
                storages: vec![],
            }
        } else {
            Device {
                name: "Pixel 8 Pro".into(),
                mode: "ADB".into(),
                android: Some("15".into()),
                battery: Some(82),
                model: Some("Google Pixel 8 Pro".into()),
                model_code: Some("Pixel 8 Pro".into()),
                storages: vec![],
            }
        };
        self.refresh(serial, &mut d);
        Ok(d)
    }

    fn refresh(&self, serial: &str, d: &mut Device) {
        let used: u64 = self.tree.lock().iter().filter(|(k, _)| k.starts_with("/sdcard/")).map(|(_, v)| v.size).sum();
        let gb = 1024u64.pow(3);
        d.storages = vec![Storage { name: "Internal storage".into(), total: 238 * gb, free: (238 * gb).saturating_sub(94 * gb + used) }];
        if serial.starts_with('R') {
            d.storages.push(Storage { name: "SD card 3A21-1F05".into(), total: 119 * gb, free: 77 * gb });
        }
    }

    fn roots(&self, serial: &str) -> Res<Vec<(String, String)>> {
        let mut r = vec![("Internal storage".to_string(), "/sdcard".to_string())];
        if serial.starts_with('R') {
            r.push(("SD card 3A21-1F05".into(), "/storage/3A21-1F05".into()));
        }
        Ok(r)
    }

    fn list(&self, _serial: &str, dir: &str) -> Res<Vec<RawEntry>> {
        std::thread::sleep(Duration::from_millis(40));
        if !self.tree.lock().get(dir).is_some_and(|n| n.is_dir) {
            return Err("No such file or directory".into());
        }
        Ok(self
            .children(dir)
            .into_iter()
            .map(|(k, n)| RawEntry {
                name: k.rsplit('/').next().unwrap_or_default().to_string(),
                is_dir: n.is_dir,
                size: n.size,
                mtime: n.mtime,
            })
            .collect())
    }

    fn pull(&self, _serial: &str, path: &str, sink: &mut dyn Write, progress: Progress) -> Res<()> {
        let node = self.tree.lock().get(path).cloned().ok_or("No such file or directory")?;
        let chunk = 4u64 << 20;
        let mut done = 0u64;
        let zeros = vec![0u8; 64 * 1024];
        while done < node.size {
            let n = chunk.min(node.size - done);
            if done < (1 << 20) {
                sink.write_all(&zeros[..(n.min(zeros.len() as u64)) as usize]).map_err(|e| e.to_string())?;
            }
            done += n;
            std::thread::sleep(Duration::from_millis(60));
            if !progress(done) {
                return Err(CANCELLED.into());
            }
        }
        Ok(())
    }

    fn push(&self, _serial: &str, path: &str, src: &mut dyn Read, mtime: i64, progress: Progress) -> Res<()> {
        let mut buf = vec![0u8; 1 << 20];
        let mut total = 0u64;
        loop {
            let n = src.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            total += n as u64;
            std::thread::sleep(Duration::from_millis(15));
            if !progress(total) {
                return Err(CANCELLED.into());
            }
        }
        self.tree.lock().insert(path.to_string(), Node { is_dir: false, size: total, mtime });
        Ok(())
    }

    fn run(&self, _serial: &str, op: Op) -> Res<()> {
        std::thread::sleep(Duration::from_millis(80));
        let mut t = self.tree.lock();
        let subtree = |t: &BTreeMap<String, Node>, p: &str| -> Vec<(String, Node)> {
            t.iter().filter(|(k, _)| *k == p || k.starts_with(&format!("{p}/"))).map(|(k, v)| (k.clone(), v.clone())).collect()
        };
        match op {
            Op::Mkdir(p) => {
                let mut acc = String::new();
                for c in p.split('/').filter(|c| !c.is_empty()) {
                    acc = format!("{acc}/{c}");
                    t.entry(acc.clone()).or_insert(Node { is_dir: true, size: 0, mtime: now_secs() });
                }
            }
            Op::Delete(p) => {
                for (k, _) in subtree(&t, &p) {
                    t.remove(&k);
                }
            }
            Op::Move(a, b) | Op::Copy(a, b) if b.starts_with(&format!("{a}/")) => return Err("Can't copy a folder into itself".into()),
            Op::Move(a, b) => {
                for (k, v) in subtree(&t, &a) {
                    t.remove(&k);
                    t.insert(format!("{b}{}", &k[a.len()..]), v);
                }
            }
            Op::Copy(a, b) => {
                for (k, v) in subtree(&t, &a) {
                    t.insert(format!("{b}{}", &k[a.len()..]), Node { mtime: now_secs(), ..v });
                }
            }
        }
        Ok(())
    }
}

// ---------- manager ----------

type Work = Box<dyn FnOnce(u64, Progress) -> Res<()> + Send>;
type Job = (u64, Option<String>, Work);
type Roots = Vec<(String, String)>;

struct State {
    bridge: Bridge,
    sessions: Vec<Session>,
    transfers: Vec<Transfer>,
    revision: u64,
    next_id: u64,
    cancelled: HashSet<u64>,
}

struct Shared {
    backend: Arc<dyn Backend>,
    st: Mutex<State>,
    ctx: OnceLock<egui::Context>,
    poke: Mutex<Option<mpsc::Sender<()>>>,
    jobs: Mutex<Option<mpsc::Sender<Job>>>,
    roots: Mutex<HashMap<String, (Instant, Roots)>>,
}

fn use_mock() -> bool {
    match std::env::var("KOMTR_ANDROID").ok().as_deref() {
        Some("adb") => return false,
        Some(m) if !m.is_empty() => return true,
        _ => {}
    }
    match std::env::var("KOMTR_SOURCE").ok().as_deref() {
        Some("mock") => true,
        Some("live") => false,
        _ => std::env::args().any(|a| a == "--mock"),
    }
}

fn shared() -> &'static Shared {
    static S: OnceLock<Shared> = OnceLock::new();
    S.get_or_init(|| {
        let backend: Arc<dyn Backend> = if use_mock() {
            let mode = std::env::var("KOMTR_ANDROID").ok().filter(|m| m != "mock").unwrap_or_default();
            Arc::new(Mock::new(mode))
        } else {
            Arc::new(Adb::new())
        };
        Shared {
            backend,
            st: Mutex::new(State {
                bridge: Bridge::Starting,
                sessions: vec![],
                transfers: vec![],
                revision: 0,
                next_id: 1,
                cancelled: HashSet::new(),
            }),
            ctx: OnceLock::new(),
            poke: Mutex::new(None),
            jobs: Mutex::new(None),
            roots: Mutex::new(HashMap::new()),
        }
    })
}

fn repaint() {
    if let Some(c) = shared().ctx.get() {
        c.request_repaint();
    }
}

pub fn ensure_started(ctx: &egui::Context) {
    let s = shared();
    if s.ctx.set(ctx.clone()).is_err() {
        return;
    }
    let (tx, rx) = mpsc::channel::<()>();
    *s.poke.lock() = Some(tx);
    if s.backend.name() == "mock" {
        evaluate();
    }
    let _ = std::thread::Builder::new().name("komtr-android".into()).spawn(move || {
        loop {
            evaluate();
            match rx.recv_timeout(Duration::from_secs(3)) {
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                _ => while rx.try_recv().is_ok() {},
            }
        }
    });
    let (jtx, jrx) = mpsc::channel::<Job>();
    *s.jobs.lock() = Some(jtx);
    let _ = std::thread::Builder::new().name("komtr-android-jobs".into()).spawn(move || {
        while let Ok((id, serial, work)) = jrx.recv() {
            run_job(id, serial, work);
        }
    });
}

pub fn snapshot() -> Snapshot {
    let s = shared();
    let st = s.st.lock();
    Snapshot { bridge: st.bridge.clone(), sessions: st.sessions.clone(), transfers: st.transfers.clone(), revision: st.revision }
}

fn poke() {
    if let Some(tx) = shared().poke.lock().as_ref() {
        let _ = tx.send(());
    }
}

fn bump() {
    shared().st.lock().revision += 1;
    repaint();
}

fn with_session(serial: &str, f: impl FnOnce(&mut Session)) {
    if let Some(s) = shared().st.lock().sessions.iter_mut().find(|s| s.serial == serial) {
        f(s);
    }
}

fn evaluate() {
    let s = shared();
    let scan = s.backend.scan();
    let mut attach = vec![];
    let mut refresh = vec![];
    {
        let mut st = s.st.lock();
        match scan {
            Err(e) => {
                st.bridge = match e {
                    ScanError::Missing => Bridge::Missing,
                    ScanError::Failed(m) => Bridge::Failed(m),
                };
                for x in st.sessions.iter_mut() {
                    x.status = Status::Disconnected;
                    x.gone_at.get_or_insert_with(Instant::now);
                }
                st.sessions.retain(|x| x.gone_at.is_none_or(|g| g.elapsed() < Duration::from_secs(20)));
            }
            Ok(found) => {
                st.bridge = Bridge::Ready;
                for f in &found {
                    let i = match st.sessions.iter().position(|x| x.serial == f.serial) {
                        Some(i) => i,
                        None => {
                            st.sessions.push(Session {
                                serial: f.serial.clone(),
                                status: Status::Connecting,
                                device: Device { name: f.model.clone(), mode: "ADB".into(), ..Default::default() },
                                misses: 0,
                                attaching: false,
                                refreshing: false,
                                refreshed: None,
                                gone_at: None,
                            });
                            st.sessions.len() - 1
                        }
                    };
                    let x = &mut st.sessions[i];
                    x.misses = 0;
                    x.gone_at = None;
                    match f.state.as_str() {
                        "device" => {
                            if matches!(x.status, Status::Ready | Status::Unlock) {
                                if !x.refreshing && x.refreshed.is_none_or(|r| r.elapsed() > Duration::from_secs(30)) {
                                    x.refreshing = true;
                                    refresh.push((x.serial.clone(), x.device.clone()));
                                }
                            } else if !x.attaching && !matches!(x.status, Status::Failed(_)) {
                                x.attaching = true;
                                x.status = Status::Connecting;
                                attach.push((x.serial.clone(), f.model.clone()));
                            }
                        }
                        "unauthorized" | "authorizing" => x.status = Status::Authorize,
                        "offline" | "connecting" => x.status = Status::Connecting,
                        "no permissions" => x.status = Status::Failed("KomtrZ has no permission to open this USB device.".into()),
                        other => x.status = Status::Failed(format!("The phone is in {other} mode.")),
                    }
                }
                for x in st.sessions.iter_mut().filter(|x| !found.iter().any(|f| f.serial == x.serial)) {
                    x.misses += 1;
                    if x.misses >= 2 {
                        x.status = Status::Disconnected;
                        x.attaching = false;
                        x.gone_at.get_or_insert_with(Instant::now);
                    }
                }
                st.sessions.retain(|x| x.gone_at.is_none_or(|g| g.elapsed() < Duration::from_secs(20)));
            }
        }
    }
    for (serial, hint) in attach {
        let b = s.backend.clone();
        let _ = std::thread::Builder::new().name("komtr-android-attach".into()).spawn(move || {
            shared().roots.lock().remove(&serial);
            let r = b.attach(&serial, &hint);
            with_session(&serial, |x| {
                x.attaching = false;
                x.refreshed = Some(Instant::now());
                match r {
                    Ok(d) => {
                        x.status = if d.storages.is_empty() && d.mode == "MTP" { Status::Unlock } else { Status::Ready };
                        x.device = d;
                    }
                    Err(e) => x.status = Status::Failed(e),
                }
            });
            bump();
        });
    }
    for (serial, mut dev) in refresh {
        let b = s.backend.clone();
        let _ = std::thread::Builder::new().name("komtr-android-refresh".into()).spawn(move || {
            b.refresh(&serial, &mut dev);
            with_session(&serial, |x| {
                x.refreshing = false;
                x.refreshed = Some(Instant::now());
                if matches!(x.status, Status::Ready) {
                    x.device.battery = dev.battery;
                    x.device.storages = dev.storages;
                }
            });
            repaint();
        });
    }
    repaint();
}

pub fn reconnect(serial: &str) {
    let s = shared();
    s.roots.lock().remove(serial);
    s.backend.forget(serial);
    with_session(serial, |x| {
        x.status = Status::Connecting;
        x.attaching = false;
    });
    if !s.st.lock().sessions.iter().any(|x| x.serial == serial) {
        s.st.lock().bridge = Bridge::Starting;
    }
    poke();
    repaint();
}

pub fn retry() {
    shared().st.lock().bridge = Bridge::Starting;
    poke();
    repaint();
}

fn refresh_soon(serial: &str) {
    with_session(serial, |x| x.refreshed = None);
    poke();
}

// ---------- phone file system ----------

fn roots(serial: &str) -> Res<Vec<(String, String)>> {
    let s = shared();
    if let Some((at, r)) = s.roots.lock().get(serial)
        && at.elapsed() < Duration::from_secs(30)
        && !r.is_empty()
    {
        return Ok(r.clone());
    }
    let r = s.backend.roots(serial)?;
    s.roots.lock().insert(serial.to_string(), (Instant::now(), r.clone()));
    Ok(r)
}

fn device_path(serial: &str, path: &str) -> Res<String> {
    let comps = rpath::components(path);
    let Some(first) = comps.first() else { return Ok("/".into()) };
    let roots = roots(serial)?;
    let base = roots.iter().find(|(n, _)| n == first).map(|(_, p)| p.clone()).ok_or("Not found")?;
    Ok(std::iter::once(base).chain(comps[1..].iter().cloned()).collect::<Vec<_>>().join("/"))
}

pub fn list_phone(serial: &str, path: &str) -> Res<Vec<Entry>> {
    let norm = rpath::normalize(path);
    if norm == "/" {
        return Ok(roots(serial)?
            .into_iter()
            .map(|(n, _)| Entry { path: format!("/{n}"), name: n, is_dir: true, size: 0, modified: launched() })
            .collect());
    }
    let dev = device_path(serial, &norm)?;
    let raw = retry_io(|| shared().backend.list(serial, &dev))?;
    Ok(raw
        .into_iter()
        .map(|r| Entry { path: rpath::join(&norm, &r.name), name: r.name, is_dir: r.is_dir, size: r.size, modified: r.mtime })
        .collect())
}

fn retry_io<T>(mut f: impl FnMut() -> Res<T>) -> Res<T> {
    let mut failures = 0;
    loop {
        match f() {
            Ok(v) => return Ok(v),
            Err(e) if e == CANCELLED => return Err(e),
            Err(e) => {
                failures += 1;
                if failures > 2 {
                    return Err(e);
                }
                std::thread::sleep(Duration::from_millis(400 * failures));
            }
        }
    }
}

fn phone_op(serial: &str, op: impl FnOnce(&dyn Fn(&str) -> Res<String>) -> Res<Op>) -> Res<()> {
    let map = |p: &str| device_path(serial, p);
    let op = op(&map)?;
    shared().backend.run(serial, op)
}

// ---------- jobs ----------

fn update(id: u64, f: impl FnOnce(&mut Transfer)) {
    if let Some(t) = shared().st.lock().transfers.iter_mut().find(|t| t.id == id) {
        f(t);
    }
    repaint();
}

fn is_cancelled(id: u64) -> bool {
    shared().st.lock().cancelled.contains(&id)
}

fn enqueue(kind: Kind, title: &str, total: u64, serial: Option<&str>, work: Work) {
    let s = shared();
    let id = {
        let mut st = s.st.lock();
        let id = st.next_id;
        st.next_id += 1;
        st.transfers.insert(0, Transfer { id, kind, title: title.to_string(), total, done: 0, state: TState::Waiting, speed: 0.0 });
        id
    };
    if let Some(tx) = s.jobs.lock().as_ref() {
        let _ = tx.send((id, serial.map(String::from), work));
    }
    repaint();
}

fn run_job(id: u64, serial: Option<String>, work: Work) {
    if is_cancelled(id) {
        return;
    }
    let start = Instant::now();
    update(id, |t| t.state = TState::Running);
    let mut last = Instant::now() - Duration::from_secs(1);
    let mut progress = |bytes: u64| {
        if last.elapsed() > Duration::from_millis(250) {
            last = Instant::now();
            let speed = bytes as f64 / start.elapsed().as_secs_f64().max(0.001);
            update(id, |t| {
                t.done = bytes;
                t.speed = speed;
            });
        }
        !is_cancelled(id)
    };
    let r = work(id, &mut progress);
    update(id, |t| match r {
        Ok(()) => {
            t.state = TState::Done;
            t.done = t.total;
        }
        Err(e) if e == CANCELLED => t.state = TState::Cancelled,
        Err(e) => t.state = TState::Failed(e),
    });
    if let Some(s) = serial {
        refresh_soon(&s);
    }
    bump();
}

pub fn cancel(id: u64) {
    let mut st = shared().st.lock();
    st.cancelled.insert(id);
    if let Some(t) = st.transfers.iter_mut().find(|t| t.id == id && t.state == TState::Waiting) {
        t.state = TState::Cancelled;
    }
    drop(st);
    repaint();
}

pub fn clear_finished() {
    shared().st.lock().transfers.retain(Transfer::active);
    repaint();
}

fn set_total(id: u64, total: u64) {
    update(id, |t| t.total = total);
}

pub fn unique_path(p: &Path) -> PathBuf {
    if !p.exists() {
        return p.to_path_buf();
    }
    let parent = p.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = p.extension().map(|s| s.to_string_lossy().into_owned());
    (2..)
        .map(|n| {
            parent.join(match &ext {
                Some(e) => format!("{stem} {n}.{e}"),
                None => format!("{stem} {n}"),
            })
        })
        .find(|c| !c.exists())
        .unwrap_or_else(|| p.to_path_buf())
}

fn mtime_of(m: &std::fs::Metadata) -> i64 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or_else(now_secs)
}

pub fn is_hidden_local(p: &Path, m: &std::fs::Metadata) -> bool {
    let dot = p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        dot || m.file_attributes() & 0x6 != 0
    }
    #[cfg(not(windows))]
    {
        let _ = m;
        dot
    }
}

pub fn list_local(dir: &str) -> Res<Vec<Entry>> {
    let rd = std::fs::read_dir(dir).map_err(|e| e.to_string())?;
    Ok(rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let m = std::fs::metadata(&p).or_else(|_| e.metadata()).ok()?;
            if is_hidden_local(&p, &m) {
                return None;
            }
            Some(Entry {
                name: e.file_name().to_string_lossy().into_owned(),
                path: p.to_string_lossy().into_owned(),
                is_dir: m.is_dir(),
                size: if m.is_dir() { 0 } else { m.len() },
                modified: mtime_of(&m),
            })
        })
        .collect())
}

pub fn upload(serial: &str, locals: Vec<PathBuf>, into: &str, delete_source: bool) {
    for url in locals {
        let base = rpath::join(into, &url.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let mut files: Vec<(PathBuf, String, u64, i64)> = vec![];
        let mut dirs: Vec<String> = vec![];
        if url.is_dir() {
            dirs.push(base.clone());
            walk(&url, &url, &base, &mut dirs, &mut files);
        } else if let Ok(m) = std::fs::metadata(&url) {
            files.push((url.clone(), base.clone(), m.len(), mtime_of(&m)));
        }
        let total = files.iter().map(|f| f.2).sum();
        let title = rpath::name(&base);
        let serial = serial.to_string();
        let ser = serial.clone();
        enqueue(
            Kind::Upload,
            &title,
            total,
            Some(&serial),
            Box::new(move |_, progress| {
                let b = &shared().backend;
                for d in &dirs {
                    phone_op(&ser, |m| Ok(Op::Mkdir(m(d)?)))?;
                }
                let mut sent = 0u64;
                for (local, remote, size, mtime) in &files {
                    let dev = device_path(&ser, remote)?;
                    let base = sent;
                    let mut f = std::fs::File::open(local).map_err(|e| e.to_string())?;
                    b.push(&ser, &dev, &mut f, *mtime, &mut |n| progress(base + n))?;
                    sent += size;
                }
                if delete_source {
                    trash_local(std::slice::from_ref(&url))?;
                }
                Ok(())
            }),
        );
    }
}

fn walk(root: &Path, dir: &Path, base: &str, dirs: &mut Vec<String>, files: &mut Vec<(PathBuf, String, u64, i64)>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(m) = std::fs::metadata(&p) else { continue };
        if is_hidden_local(&p, &m) {
            continue;
        }
        let rel = p.strip_prefix(root).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default();
        let remote = rpath::join(base, &rel);
        if m.is_dir() {
            dirs.push(remote);
            walk(root, &p, base, dirs, files);
        } else {
            files.push((p, remote, m.len(), mtime_of(&m)));
        }
    }
}

fn collect(serial: &str, remote: &str, local: &Path, files: &mut Vec<(Entry, PathBuf)>) -> Res<()> {
    std::fs::create_dir_all(local).map_err(|e| e.to_string())?;
    for child in list_phone(serial, remote)? {
        let target = local.join(&child.name);
        if child.is_dir {
            collect(serial, &child.path, &target, files)?;
        } else {
            files.push((child, target));
        }
    }
    Ok(())
}

fn pull_file(serial: &str, e: &Entry, target: &Path, progress: Progress) -> Res<()> {
    if let Some(p) = target.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let mut tmp = target.as_os_str().to_owned();
    tmp.push(".komtrpart");
    let tmp = PathBuf::from(tmp);
    let dev = device_path(serial, &e.path)?;
    let r = (|| {
        let f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        let mut w = BufWriter::with_capacity(1 << 20, f);
        shared().backend.pull(serial, &dev, &mut w, progress)?;
        let f = w.into_inner().map_err(|e| e.to_string())?;
        let _ = f.set_modified(UNIX_EPOCH + Duration::from_secs(e.modified.max(0) as u64));
        drop(f);
        let _ = std::fs::remove_file(target);
        std::fs::rename(&tmp, target).map_err(|e| e.to_string())
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

pub fn download(serial: &str, entries: Vec<Entry>, to: PathBuf, reveal: bool, delete_source: bool) {
    for e in entries {
        let ser = serial.to_string();
        let to = to.clone();
        enqueue(
            Kind::Download,
            &e.name.clone(),
            if e.is_dir { 0 } else { e.size },
            Some(serial),
            Box::new(move |id, progress| {
                let target = unique_path(&to.join(&e.name));
                let mut files = vec![];
                if e.is_dir {
                    collect(&ser, &e.path, &target, &mut files)?;
                    set_total(id, files.iter().map(|f| f.0.size).sum());
                } else {
                    files.push((e.clone(), target.clone()));
                }
                let mut got = 0u64;
                for (entry, path) in &files {
                    let base = got;
                    pull_file(&ser, entry, path, &mut |n| progress(base + n))?;
                    got += entry.size;
                }
                if delete_source {
                    phone_op(&ser, |m| Ok(Op::Delete(m(&e.path)?)))?;
                }
                if reveal {
                    reveal_local(&target);
                }
                Ok(())
            }),
        );
    }
}

pub fn open_remote(serial: &str, e: Entry) {
    let dir = std::env::temp_dir().join(format!("KomtrOpen-{:06x}", (now_secs() as u64 ^ e.size) & 0xFF_FFFF));
    let ser = serial.to_string();
    enqueue(
        Kind::Download,
        &e.name.clone(),
        e.size,
        Some(serial),
        Box::new(move |_, progress| {
            let target = dir.join(&e.name);
            pull_file(&ser, &e, &target, progress)?;
            open_local(&target);
            Ok(())
        }),
    );
}

pub fn paste(serial: &str, entries: Vec<Entry>, into: &str, mv: bool, existing: &HashSet<String>) {
    let dir = rpath::normalize(into);
    for e in entries {
        if mv && rpath::parent(&e.path) == dir {
            continue;
        }
        if e.is_dir && dir.starts_with(&format!("{}/", rpath::normalize(&e.path))) {
            continue;
        }
        let mut name = e.name.clone();
        let (stem, ext) = match e.name.rsplit_once('.') {
            Some((s, x)) if !s.is_empty() && !e.is_dir => (s.to_string(), Some(x.to_string())),
            _ => (e.name.clone(), None),
        };
        let mut n = 2;
        while existing.contains(&name) {
            name = match &ext {
                Some(x) => format!("{stem} {n}.{x}"),
                None => format!("{stem} {n}"),
            };
            n += 1;
        }
        let dest = rpath::join(&dir, &name);
        let ser = serial.to_string();
        enqueue(
            if mv { Kind::Move } else { Kind::Copy },
            &e.name,
            0,
            Some(serial),
            Box::new(move |_, _| {
                phone_op(&ser, |m| Ok(if mv { Op::Move(m(&e.path)?, m(&dest)?) } else { Op::Copy(m(&e.path)?, m(&dest)?) }))
            }),
        );
    }
}

pub fn delete(serial: &str, entries: Vec<Entry>) {
    for e in entries {
        let ser = serial.to_string();
        enqueue(Kind::Delete, &e.name.clone(), 0, Some(serial), Box::new(move |_, _| phone_op(&ser, |m| Ok(Op::Delete(m(&e.path)?)))));
    }
}

pub fn mkdir(serial: &str, path: &str) {
    let ser = serial.to_string();
    let p = path.to_string();
    enqueue(Kind::Copy, &rpath::name(path), 0, Some(serial), Box::new(move |_, _| phone_op(&ser, |m| Ok(Op::Mkdir(m(&p)?)))));
}

pub fn rename(serial: &str, e: Entry, name: &str) {
    let dest = rpath::join(&rpath::parent(&e.path), name);
    let ser = serial.to_string();
    enqueue(Kind::Move, name, 0, Some(serial), Box::new(move |_, _| phone_op(&ser, |m| Ok(Op::Move(m(&e.path)?, m(&dest)?)))));
}

// ---------- local file system ----------

fn copy_tree(from: &Path, to: &Path) -> Res<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
        for e in std::fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
            copy_tree(&e.path(), &to.join(e.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ()).map_err(|e| e.to_string())
    }
}

pub fn local_paste(urls: Vec<PathBuf>, into: PathBuf, mv: bool) {
    for url in urls {
        if mv && url.parent() == Some(into.as_path()) {
            continue;
        }
        if into.starts_with(&url) {
            continue;
        }
        let into = into.clone();
        let name = url.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        enqueue(
            if mv { Kind::Move } else { Kind::Copy },
            &name.clone(),
            0,
            None,
            Box::new(move |_, _| {
                let target = unique_path(&into.join(&name));
                if mv {
                    if std::fs::rename(&url, &target).is_ok() {
                        return Ok(());
                    }
                    copy_tree(&url, &target)?;
                    if url.is_dir() { std::fs::remove_dir_all(&url) } else { std::fs::remove_file(&url) }.map_err(|e| e.to_string())
                } else {
                    copy_tree(&url, &target)
                }
            }),
        );
    }
}

pub fn local_trash(urls: Vec<PathBuf>) {
    for url in urls {
        let name = url.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        enqueue(Kind::Delete, &name, 0, None, Box::new(move |_, _| trash_local(&[url])));
    }
}

pub fn local_mkdir(path: PathBuf) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    enqueue(Kind::Copy, &name, 0, None, Box::new(move |_, _| std::fs::create_dir(&path).map_err(|e| e.to_string())));
}

pub fn local_rename(path: PathBuf, name: &str) {
    let dest = path.with_file_name(name);
    enqueue(
        Kind::Move,
        name,
        0,
        None,
        Box::new(move |_, _| {
            if dest.exists() {
                return Err("An item with that name already exists.".into());
            }
            std::fs::rename(&path, &dest).map_err(|e| e.to_string())
        }),
    );
}

#[cfg(windows)]
fn trash_local(paths: &[PathBuf]) -> Res<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SHFILEOPSTRUCTW, SHFileOperationW,
    };
    let mut from: Vec<u16> = vec![];
    for p in paths {
        from.extend(p.as_os_str().encode_wide());
        from.push(0);
    }
    from.push(0);
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: windows::core::PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_SILENT.0 | FOF_NOERRORUI.0) as u16,
        ..Default::default()
    };
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc != 0 || op.fAnyOperationsAborted.as_bool() {
        return Err(format!("Couldn't move to the Recycle Bin (error {rc})."));
    }
    Ok(())
}

#[cfg(not(windows))]
fn trash_local(paths: &[PathBuf]) -> Res<()> {
    let trash = dirs::home_dir().map(|h| h.join(".Trash")).filter(|t| t.is_dir()).ok_or("Move to Trash isn't available here.")?;
    for p in paths {
        let name = p.file_name().ok_or("Bad path")?;
        std::fs::rename(p, unique_path(&trash.join(name))).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(windows)]
pub fn open_local(path: &Path) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};
    let file = HSTRING::from(path.as_os_str());
    unsafe {
        ShellExecuteW(None, w!("open"), &file, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

#[cfg(not(windows))]
pub fn open_local(path: &Path) {
    let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let _ = Command::new(opener).arg(path).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}

pub fn open_url(url: &str) {
    open_local(Path::new(url));
}

pub fn reveal_local(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg("-R").arg(path).spawn();
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        if let Some(p) = path.parent() {
            open_local(p);
        }
    }
}

pub fn utc_offset() -> i64 {
    static O: OnceLock<i64> = OnceLock::new();
    *O.get_or_init(|| {
        #[cfg(windows)]
        {
            use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
            let (l, u) = unsafe { (GetLocalTime(), GetSystemTime()) };
            let secs = |t: &windows::Win32::Foundation::SYSTEMTIME| {
                days_from_civil(t.wYear as i64, t.wMonth as i64, t.wDay as i64) * 86_400
                    + t.wHour as i64 * 3600
                    + t.wMinute as i64 * 60
                    + t.wSecond as i64
            };
            ((secs(&l) - secs(&u)) as f64 / 900.0).round() as i64 * 900
        }
        #[cfg(not(windows))]
        {
            Command::new("date")
                .arg("+%z")
                .output()
                .ok()
                .and_then(|o| {
                    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
                    let sign = if s.starts_with('-') { -1 } else { 1 };
                    let d = s.trim_start_matches(['+', '-']);
                    let h: i64 = d.get(0..2)?.parse().ok()?;
                    let m: i64 = d.get(2..4)?.parse().ok()?;
                    Some(sign * (h * 3600 + m * 60))
                })
                .unwrap_or(0)
        }
    })
}

#[cfg(any(windows, test))]
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { yoe + era * 400 + 1 } else { yoe + era * 400 }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_paths() {
        assert_eq!(rpath::normalize("/a//b/../c/"), "/a/c");
        assert_eq!(rpath::parent("/Internal storage"), "/");
        assert_eq!(rpath::parent("/"), "/");
        assert_eq!(rpath::join("/Internal storage", "DCIM"), "/Internal storage/DCIM");
        assert_eq!(rpath::name("/a/b c"), "b c");
    }

    #[test]
    fn marketing_names() {
        assert_eq!(marketing("samsung", "SM-S928B", None), "Samsung Galaxy S24 Ultra");
        assert_eq!(marketing("Google", "Pixel 8 Pro", None), "Google Pixel 8 Pro");
        assert_eq!(marketing("Xiaomi", "2201123G", Some("Xiaomi 12")), "Xiaomi 12");
    }

    #[test]
    fn calendar_round_trip() {
        let d = days_from_civil(2026, 12, 15);
        assert_eq!(civil_from_days(d), (2026, 12, 15));
        assert_eq!(days_from_civil(1970, 1, 1), 0);
    }

    #[test]
    fn mock_tree_ops() {
        let m = Mock::new(String::new());
        assert!(m.list("x", "/sdcard/DCIM/Camera").unwrap().len() > 20);
        m.run("x", Op::Mkdir("/sdcard/New/Sub".into())).unwrap();
        m.run("x", Op::Move("/sdcard/New".into(), "/sdcard/Old".into())).unwrap();
        assert!(m.list("x", "/sdcard/Old").unwrap().iter().any(|e| e.name == "Sub"));
        m.run("x", Op::Delete("/sdcard/Old".into())).unwrap();
        assert!(m.list("x", "/sdcard/Old").is_err());
    }
}
