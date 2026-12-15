use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_secs(5);
const SAVE_EVERY: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DayActivity {
    pub seconds: f64,
    pub hours: Vec<f64>,
    pub apps: HashMap<String, f64>,
}

impl Default for DayActivity {
    fn default() -> Self {
        Self { seconds: 0.0, hours: vec![0.0; 24], apps: HashMap::new() }
    }
}

impl DayActivity {
    pub fn add(&mut self, s: f64, hour: usize, app: Option<&str>) {
        self.seconds += s;
        if self.hours.len() < 24 {
            self.hours.resize(24, 0.0);
        }
        if let Some(h) = self.hours.get_mut(hour) {
            *h += s;
        }
        if let Some(a) = app {
            *self.apps.entry(a.to_string()).or_default() += s;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalNow {
    pub day: i32,
    pub hour: u32,
}

pub struct Sample {
    pub active: bool,
    pub app: Option<String>,
}

trait Backend: Send {
    fn now(&self) -> LocalNow;
    fn sample(&mut self) -> Sample;
    fn display_name(&self, app: &str) -> Option<String>;
    fn persist(&self) -> bool;
    fn seed(&self) -> BTreeMap<i32, DayActivity> {
        BTreeMap::new()
    }
}

#[derive(Default)]
pub struct Store {
    pub days: BTreeMap<i32, DayActivity>,
    pub names: HashMap<String, String>,
    pub today: Option<LocalNow>,
    pub revision: u64,
}

impl Store {
    pub fn day(&self, d: i32) -> Option<&DayActivity> {
        self.days.get(&d)
    }

    pub fn seconds(&self, d: i32) -> f64 {
        self.days.get(&d).map(|x| x.seconds).unwrap_or(0.0)
    }

    pub fn name(&self, app: &str) -> String {
        self.names.get(app).cloned().unwrap_or_else(|| fallback_name(app))
    }
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Saved {
    own: BTreeMap<String, DayActivity>,
    names: HashMap<String, String>,
}

static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
static STARTED: OnceLock<()> = OnceLock::new();

fn store() -> &'static Mutex<Store> {
    STORE.get_or_init(|| Mutex::new(Store::default()))
}

pub fn with<R>(f: impl FnOnce(&Store) -> R) -> R {
    f(&store().lock())
}

pub fn today() -> LocalNow {
    store().lock().today.unwrap_or_else(|| backend().now())
}

#[allow(dead_code)]
pub fn today_badge() -> Option<String> {
    let s = store().lock();
    let t = s.today?;
    s.day(t.day).filter(|d| d.seconds > 0.0).map(|d| duration(d.seconds))
}

fn mock() -> bool {
    !cfg!(any(windows, target_os = "macos"))
        || std::env::var_os("KOMTR_SOURCE").is_some_and(|v| v == "mock")
        || std::env::args().any(|a| a == "--mock")
}

fn backend() -> Box<dyn Backend> {
    if mock() {
        return Box::new(mock::Mock::new());
    }
    #[cfg(windows)]
    {
        Box::new(win::Win)
    }
    #[cfg(target_os = "macos")]
    {
        Box::new(mac::Mac)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Box::new(mock::Mock::new())
    }
}

fn file() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("KomtrZ").join("activity.json"))
}

fn load() -> Saved {
    file().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

#[allow(dead_code)]
pub fn save() {
    let s = store().lock();
    if STARTED.get().is_none() || mock() {
        return;
    }
    let saved = Saved { own: s.days.iter().map(|(d, v)| (key(*d), v.clone())).collect(), names: s.names.clone() };
    drop(s);
    write(&saved);
}

fn write(saved: &Saved) {
    let Some(path) = file() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(bytes) = serde_json::to_vec(saved) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

pub fn start(ctx: &egui::Context) {
    if STARTED.set(()).is_err() {
        return;
    }
    let mut b = backend();
    {
        let mut s = store().lock();
        if b.persist() {
            let saved = load();
            s.days = saved.own.into_iter().filter_map(|(k, v)| parse_key(&k).map(|d| (d, v))).collect();
            s.names = saved.names;
        } else {
            s.days = b.seed();
            for id in s.days.values().flat_map(|d| d.apps.keys()).cloned().collect::<Vec<_>>() {
                if let Some(n) = b.display_name(&id) {
                    s.names.insert(id, n);
                }
            }
        }
        s.today = Some(b.now());
        s.revision += 1;
    }
    let ctx = ctx.clone();
    let _ = std::thread::Builder::new().name("komtr-activity".into()).spawn(move || {
        let mut last = Instant::now();
        let mut last_save = Instant::now();
        let mut dirty = false;
        loop {
            std::thread::sleep(TICK);
            let now = Instant::now();
            let elapsed = now.duration_since(last).as_secs_f64();
            last = now;
            let local = b.now();
            let sample = b.sample();
            let mut s = store().lock();
            let mut changed = s.today != Some(local);
            s.today = Some(local);
            if elapsed > 0.0 && elapsed < 120.0 && sample.active {
                if let Some(app) = &sample.app
                    && !s.names.contains_key(app)
                    && let Some(n) = b.display_name(app)
                {
                    s.names.insert(app.clone(), n);
                }
                s.days.entry(local.day).or_default().add(elapsed, local.hour as usize, sample.app.as_deref());
                changed = true;
                dirty = true;
            }
            if changed {
                s.revision = s.revision.wrapping_add(1);
            }
            let snapshot = (b.persist() && dirty && last_save.elapsed() >= SAVE_EVERY)
                .then(|| Saved { own: s.days.iter().map(|(d, v)| (key(*d), v.clone())).collect(), names: s.names.clone() });
            drop(s);
            if let Some(saved) = snapshot {
                write(&saved);
                last_save = Instant::now();
                dirty = false;
            }
            if changed {
                ctx.request_repaint();
            }
        }
    });
}

// ---------- calendar ----------

pub fn days_from_civil(y: i32, m: u32, d: u32) -> i32 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i32;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i32 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil_from_days(z: i32) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { yoe + era * 400 + 1 } else { yoe + era * 400 }, m, d)
}

pub fn weekday(day: i32) -> u32 {
    (day + 3).rem_euclid(7) as u32
}

pub fn key(day: i32) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn parse_key(k: &str) -> Option<i32> {
    let mut it = k.split('-');
    let y = it.next()?.parse().ok()?;
    let m = it.next()?.parse().ok()?;
    let d = it.next()?.parse().ok()?;
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| days_from_civil(y, m, d))
}

pub const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
pub const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

pub fn date_text(day: i32) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{}, {} {d}, {y}", WEEKDAYS[weekday(day) as usize], MONTHS[m as usize - 1])
}

pub fn duration(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    let (d, h, m, sec) = (s / 86400, (s % 86400) / 3600, (s % 3600) / 60, s % 60);
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else if m > 0 {
        format!("{m}m {sec}s")
    } else {
        format!("{sec}s")
    }
}

fn fallback_name(app: &str) -> String {
    let file = app.rsplit(['\\', '/']).next().unwrap_or(app);
    let stem = [".exe", ".EXE", ".app"].iter().find_map(|x| file.strip_suffix(x)).unwrap_or(file);
    let mut c = stem.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

// ---------- Windows ----------

#[cfg(windows)]
mod win {
    use super::{Backend, LocalNow, Sample, days_from_civil};
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount};
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetForegroundWindow, GetWindowThreadProcessId};
    use windows::core::{BOOL, HSTRING, PWSTR, w};

    pub struct Win;

    fn idle_seconds() -> f64 {
        let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        unsafe {
            if !GetLastInputInfo(&mut info).as_bool() {
                return 0.0;
            }
            GetTickCount().wrapping_sub(info.dwTime) as f64 / 1000.0
        }
    }

    fn image_path(pid: u32) -> Option<String> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
            let _ = CloseHandle(h);
            ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
        }
    }

    unsafe extern "system" fn hosted_child(hwnd: HWND, l: LPARAM) -> BOOL {
        let st = unsafe { &mut *(l.0 as *mut (u32, u32)) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid != 0 && pid != st.0 {
            st.1 = pid;
            return BOOL(0);
        }
        BOOL(1)
    }

    fn foreground() -> Option<String> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_invalid() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 {
                return None;
            }
            let path = image_path(pid)?;
            if file_name(&path).eq_ignore_ascii_case("ApplicationFrameHost.exe") {
                let mut st = (pid, 0u32);
                let _ = EnumChildWindows(Some(hwnd), Some(hosted_child), LPARAM(&mut st as *mut _ as isize));
                if st.1 != 0 {
                    return image_path(st.1).or(Some(path));
                }
            }
            Some(path)
        }
    }

    fn file_name(p: &str) -> &str {
        p.rsplit('\\').next().unwrap_or(p)
    }

    impl Backend for Win {
        fn now(&self) -> LocalNow {
            let t = unsafe { GetLocalTime() };
            LocalNow { day: days_from_civil(t.wYear as i32, t.wMonth as u32, t.wDay as u32), hour: t.wHour as u32 }
        }

        fn sample(&mut self) -> Sample {
            if idle_seconds() >= 300.0 {
                return Sample { active: false, app: None };
            }
            let app = foreground();
            let locked = app.as_deref().map(file_name).is_some_and(|f| f.eq_ignore_ascii_case("LockApp.exe"));
            Sample { active: !locked, app }
        }

        fn display_name(&self, app: &str) -> Option<String> {
            unsafe {
                let path = HSTRING::from(app);
                let size = GetFileVersionInfoSizeW(&path, None);
                if size == 0 {
                    return None;
                }
                let mut buf = vec![0u8; size as usize];
                GetFileVersionInfoW(&path, None, size, buf.as_mut_ptr().cast()).ok()?;
                let mut p: *mut core::ffi::c_void = std::ptr::null_mut();
                let mut len = 0u32;
                let mut langs = vec![];
                if VerQueryValueW(buf.as_ptr().cast(), w!("\\VarFileInfo\\Translation"), &mut p, &mut len).as_bool() && len >= 4 {
                    let pairs = std::slice::from_raw_parts(p as *const u16, (len / 2) as usize);
                    langs.extend(pairs.chunks(2).filter(|c| c.len() == 2).map(|c| format!("{:04x}{:04x}", c[0], c[1])));
                }
                langs.extend(["040904b0".to_string(), "040904e4".to_string()]);
                for lang in langs {
                    let sub = HSTRING::from(format!("\\StringFileInfo\\{lang}\\FileDescription"));
                    if VerQueryValueW(buf.as_ptr().cast(), &sub, &mut p, &mut len).as_bool() && len > 1 {
                        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p as *const u16, len as usize));
                        let s = s.trim_end_matches('\0').trim();
                        if !s.is_empty() {
                            return Some(s.to_string());
                        }
                    }
                }
                None
            }
        }

        fn persist(&self) -> bool {
            true
        }
    }
}

// ---------- macOS ----------

#[cfg(target_os = "macos")]
mod mac {
    use super::{Backend, LocalNow, Sample, days_from_civil};
    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::AnyObject;
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSBundle, NSDictionary, NSFileManager, NSNumber, NSString, ns_string};
    use std::ffi::c_void;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event: u32) -> f64;
        fn CGMainDisplayID() -> u32;
        fn CGDisplayIsAsleep(display: u32) -> i32;
        fn CGSessionCopyCurrentDictionary() -> *mut c_void;
    }

    pub struct Mac;

    fn idle_seconds() -> f64 {
        unsafe { CGEventSourceSecondsSinceLastEventType(0, u32::MAX) }
    }

    fn locked() -> bool {
        let raw = unsafe { CGSessionCopyCurrentDictionary() };
        let Some(dict) = (unsafe { Retained::from_raw(raw.cast::<NSDictionary<NSString, AnyObject>>()) }) else {
            return false;
        };
        dict.objectForKey(ns_string!("CGSSessionScreenIsLocked")).and_then(|v| v.downcast::<NSNumber>().ok()).is_some_and(|n| n.boolValue())
    }

    fn frontmost() -> Option<String> {
        let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        let url = app.bundleURL().or_else(|| app.executableURL())?;
        url.path().map(|p| p.to_string()).filter(|p| !p.is_empty())
    }

    impl Backend for Mac {
        fn now(&self) -> LocalNow {
            let mut tm: libc::tm = unsafe { std::mem::zeroed() };
            unsafe {
                let t = libc::time(std::ptr::null_mut());
                libc::localtime_r(&t, &mut tm);
            }
            LocalNow { day: days_from_civil(tm.tm_year + 1900, (tm.tm_mon + 1) as u32, tm.tm_mday as u32), hour: tm.tm_hour as u32 }
        }

        fn sample(&mut self) -> Sample {
            let active = idle_seconds() < 300.0 && unsafe { CGDisplayIsAsleep(CGMainDisplayID()) } == 0 && !autoreleasepool(|_| locked());
            Sample { active, app: if active { autoreleasepool(|_| frontmost()) } else { None } }
        }

        fn display_name(&self, app: &str) -> Option<String> {
            autoreleasepool(|_| {
                let path = NSString::from_str(app);
                let shown = NSBundle::bundleWithPath(&path)
                    .and_then(|b| b.objectForInfoDictionaryKey(ns_string!("CFBundleDisplayName")))
                    .and_then(|v| v.downcast::<NSString>().ok())
                    .map(|s| s.to_string())
                    .filter(|s| !s.trim().is_empty());
                let name =
                    shown.unwrap_or_else(|| NSFileManager::defaultManager().displayNameAtPath(&path).to_string().replace(".app", ""));
                Some(name).filter(|s| !s.trim().is_empty())
            })
        }

        fn persist(&self) -> bool {
            true
        }
    }
}

// ---------- mock ----------

mod mock {
    use super::{Backend, DayActivity, LocalNow, Sample};
    use std::collections::BTreeMap;
    use std::time::{SystemTime, UNIX_EPOCH};

    pub const APPS: [(&str, &str, f64); 10] = [
        (r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe", "Microsoft Edge", 0.30),
        (r"C:\Users\Alex\AppData\Local\Programs\Microsoft VS Code\Code.exe", "Visual Studio Code", 0.24),
        (r"C:\Program Files\WindowsApps\MSTeams_8wekyb3d8bbwe\ms-teams.exe", "Microsoft Teams", 0.12),
        (r"C:\Windows\explorer.exe", "Windows Explorer", 0.08),
        (r"C:\Users\Alex\AppData\Roaming\Spotify\Spotify.exe", "Spotify", 0.07),
        (r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal_8wekyb3d8bbwe\WindowsTerminal.exe", "Windows Terminal", 0.06),
        (r"C:\Program Files\Microsoft Office\root\Office16\OUTLOOK.EXE", "Microsoft Outlook", 0.05),
        (r"C:\Users\Alex\AppData\Local\slack\slack.exe", "Slack", 0.04),
        (r"C:\Program Files\Microsoft Office\root\Office16\EXCEL.EXE", "Microsoft Excel", 0.03),
        (r"C:\Program Files\Figma\Figma.exe", "Figma", 0.01),
    ];

    pub struct Mock {
        offset: i64,
        n: u64,
    }

    impl Mock {
        pub fn new() -> Self {
            Self { offset: utc_offset(), n: 0 }
        }

        fn local(&self) -> (i32, u32, f64) {
            let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) + self.offset;
            let day = secs.div_euclid(86400) as i32;
            let rem = secs.rem_euclid(86400);
            (day, (rem / 3600) as u32, (rem % 3600) as f64)
        }
    }

    fn utc_offset() -> i64 {
        let out = std::process::Command::new("date").arg("+%z").output().ok();
        let s = out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        if s.len() != 5 {
            return 0;
        }
        let sign = if s.starts_with('-') { -1 } else { 1 };
        let h: i64 = s[1..3].parse().unwrap_or(0);
        let m: i64 = s[3..5].parse().unwrap_or(0);
        sign * (h * 3600 + m * 60)
    }

    fn rand(seed: u64) -> f64 {
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
        x ^= x >> 31;
        x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x ^= x >> 29;
        (x >> 11) as f64 / (1u64 << 53) as f64
    }

    const PROFILE: [f64; 24] =
        [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.05, 0.35, 0.9, 1.0, 0.95, 0.45, 0.8, 1.0, 0.95, 0.85, 0.6, 0.2, 0.15, 0.35, 0.4, 0.25, 0.05];
    const WEEKEND: [f64; 24] =
        [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.1, 0.3, 0.4, 0.2, 0.15, 0.3, 0.35, 0.2, 0.1, 0.05, 0.2, 0.5, 0.55, 0.35, 0.1];

    fn day(d: i32, upto: Option<(u32, f64)>) -> DayActivity {
        let weekend = super::weekday(d) >= 5;
        let r = rand(d as u64);
        let off = if weekend { r < 0.35 } else { r < 0.05 };
        let mut out = DayActivity::default();
        if off {
            return out;
        }
        let intensity = 0.45 + 0.7 * rand(d as u64 ^ 0xABCD);
        let profile = if weekend { &WEEKEND } else { &PROFILE };
        for h in 0..24u32 {
            let mut secs = (profile[h as usize] * intensity * 3600.0 * (0.7 + 0.5 * rand((d as u64) << 8 | h as u64))).min(3600.0);
            if let Some((now_h, into)) = upto {
                if h > now_h {
                    break;
                }
                if h == now_h {
                    secs = secs.min(into * 0.85);
                }
            }
            if secs < 60.0 {
                continue;
            }
            let secs = (secs / 30.0).round() * 30.0;
            let mut left = secs;
            for (i, (id, _, share)) in super::mock::APPS.iter().enumerate() {
                let jitter = 0.5 + rand((d as u64) << 16 | (h as u64) << 4 | i as u64);
                let s = (secs * share * jitter).min(left);
                if s > 0.0 {
                    out.apps.entry(id.to_string()).and_modify(|v| *v += s).or_insert(s);
                    left -= s;
                }
            }
            if left > 0.0 {
                *out.apps.entry(super::mock::APPS[0].0.to_string()).or_default() += left;
            }
            out.seconds += secs;
            out.hours[h as usize] = secs;
        }
        out
    }

    impl Backend for Mock {
        fn now(&self) -> LocalNow {
            let (day, hour, _) = self.local();
            LocalNow { day, hour }
        }

        fn sample(&mut self) -> Sample {
            self.n += 1;
            let i = ((self.n / 6) as usize) % 4;
            Sample { active: true, app: Some(APPS[i].0.to_string()) }
        }

        fn display_name(&self, app: &str) -> Option<String> {
            APPS.iter().find(|a| a.0 == app).map(|a| a.1.to_string())
        }

        fn persist(&self) -> bool {
            false
        }

        fn seed(&self) -> BTreeMap<i32, DayActivity> {
            let (today, hour, into) = self.local();
            let first = today - 300;
            let mut out = BTreeMap::new();
            for d in first..=today {
                let a = day(d, (d == today).then_some((hour, into)));
                if a.seconds > 0.0 {
                    out.insert(d, a);
                }
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_round_trips() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(weekday(0), 3);
        let d = days_from_civil(2026, 12, 15);
        assert_eq!(civil_from_days(d), (2026, 12, 15));
        assert_eq!(key(d), "2026-12-15");
        assert_eq!(parse_key("2026-12-15"), Some(d));
        assert_eq!(date_text(d), "Tue, Dec 15, 2026");
    }

    #[test]
    fn durations_match_mac() {
        assert_eq!(duration(45.0), "45s");
        assert_eq!(duration(90.0), "1m 30s");
        assert_eq!(duration(3.0 * 3600.0 + 120.0), "3h 2m");
    }
}
