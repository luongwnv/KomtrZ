use parking_lot::{Mutex, MutexGuard};
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Direct,
    Store,
    System,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Homebrew,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Self::Direct => "Direct",
            Self::Store if MAC => "App Store",
            Self::Store => "Store",
            Self::System if MAC => "Apple",
            Self::System => "System",
            Self::Homebrew => "Homebrew",
        }
    }
}

#[derive(Clone, Debug)]
pub struct InstalledApp {
    pub id: String,
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub ident: String,
    pub location: String,
    pub icon: String,
    pub logo: String,
    pub launch: String,
    pub uninstall: String,
    pub estimated: Option<u64>,
    pub size: Option<u64>,
    pub last_opened: Option<u64>,
    pub installed: Option<u64>,
    pub source: Source,
    pub arch: String,
}

impl InstalledApp {
    pub fn packaged(&self) -> bool {
        self.id.starts_with("pkg:")
    }

    pub fn to_trash(&self) -> bool {
        MAC && self.uninstall.is_empty()
    }
}

pub const MAC: bool = cfg!(target_os = "macos");

#[derive(Clone, Debug)]
pub struct Update {
    pub name: String,
    pub id: String,
    pub installed: String,
    pub available: String,
    pub source: String,
    pub desc: String,
}

#[derive(Default)]
pub struct Model {
    pub apps: Vec<InstalledApp>,
    pub loading_apps: bool,
    pub updates: Vec<Update>,
    pub loading_updates: bool,
    pub updates_checked: Option<u64>,
    pub winget: bool,
    pub busy: HashMap<String, String>,
    toasts: Vec<(String, bool)>,
    mock: bool,
    started: bool,
}

trait Backend: Sync {
    fn scan(&self) -> Vec<InstalledApp>;
    fn measure(&self, app: &InstalledApp) -> Option<u64>;
    fn winget(&self) -> bool;
    fn check_updates(&self, refresh: bool) -> Result<Vec<Update>, String>;
    fn annotate(&self, _apps: &mut [InstalledApp]) {}
    fn uninstall(&self, app: &InstalledApp) -> Result<(), String>;
    fn upgrade(&self, id: Option<&str>) -> Result<(), String>;
    fn open(&self, app: &InstalledApp) -> Result<(), String>;
    fn reveal(&self, path: &str);
    fn open_url(&self, url: &str);
}

fn backend(mock: bool) -> &'static dyn Backend {
    #[cfg(windows)]
    if !mock {
        return &win::Windows;
    }
    #[cfg(target_os = "macos")]
    if !mock {
        return &mac::Mac;
    }
    let _ = mock;
    &mock::Mock
}

fn state() -> &'static Mutex<Model> {
    static MODEL: OnceLock<Mutex<Model>> = OnceLock::new();
    MODEL.get_or_init(|| Mutex::new(Model::default()))
}

pub fn model() -> MutexGuard<'static, Model> {
    state().lock()
}

fn be() -> &'static dyn Backend {
    backend(model().mock)
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn ago(at: Option<u64>) -> String {
    let Some(at) = at else { return "Never".into() };
    let s = now().saturating_sub(at);
    if s < 60 {
        return "Just now".into();
    }
    if s < 3600 {
        return format!("{}m ago", s / 60);
    }
    if s < 86400 {
        return format!("{}h ago", s / 3600);
    }
    let days = s / 86400;
    match days {
        1 => "Yesterday".into(),
        2..14 => format!("{days} days ago"),
        14..60 => format!("{} weeks ago", days / 7),
        60..730 => format!("{} months ago", days / 30),
        _ => format!("{} years ago", days / 365),
    }
}

pub fn arch_warn(arch: &str) -> bool {
    let host = std::env::var("PROCESSOR_ARCHITEW6432").or_else(|_| std::env::var("PROCESSOR_ARCHITECTURE")).unwrap_or_default();
    arch == "Intel" || arch.eq_ignore_ascii_case("x86") || (arch.eq_ignore_ascii_case("x64") && host.eq_ignore_ascii_case("arm64"))
}

pub fn take_toast() -> Option<(String, bool)> {
    let mut m = model();
    if m.toasts.is_empty() { None } else { Some(m.toasts.remove(0)) }
}

fn toast(m: &mut Model, msg: impl Into<String>, err: bool) {
    m.toasts.push((msg.into(), err));
}

pub fn load_all(ctx: &egui::Context, mock: bool) {
    {
        let mut m = model();
        if m.started {
            return;
        }
        m.started = true;
        m.mock = mock;
    }
    load_apps(ctx);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let has = be().winget();
        model().winget = has;
        ctx.request_repaint();
        if has {
            check(&ctx, false);
        }
    });
}

pub fn load_apps(ctx: &egui::Context) {
    {
        let mut m = model();
        if m.loading_apps {
            return;
        }
        m.loading_apps = true;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let found = be().scan();
        {
            let mut m = model();
            let old: HashMap<String, Option<u64>> = m.apps.iter().map(|a| (a.id.clone(), a.size)).collect();
            m.apps = found
                .iter()
                .cloned()
                .map(|mut a| {
                    a.size = old.get(&a.id).copied().flatten();
                    a
                })
                .collect();
            m.loading_apps = false;
        }
        ctx.request_repaint();
        measure_all(&ctx, &found);
    });
}

fn measure_all(ctx: &egui::Context, apps: &[InstalledApp]) {
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 6);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(app) = apps.get(i) else { break };
                    let size = be().measure(app).or(app.estimated).unwrap_or(0);
                    if let Some(a) = model().apps.iter_mut().find(|a| a.id == app.id) {
                        a.size = Some(size);
                    }
                    ctx.request_repaint();
                }
            });
        }
    });
}

pub fn check_updates(ctx: &egui::Context) {
    check(ctx, true);
}

fn check(ctx: &egui::Context, refresh: bool) {
    {
        let mut m = model();
        if m.loading_updates || !m.winget {
            return;
        }
        m.loading_updates = true;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = be().check_updates(refresh);
        let mut m = model();
        match r {
            Ok(list) => {
                m.updates = list;
                let b = backend(m.mock);
                b.annotate(&mut m.apps);
            }
            Err(e) => toast(&mut m, e, true),
        }
        m.loading_updates = false;
        m.updates_checked = Some(now());
        drop(m);
        ctx.request_repaint();
    });
}

pub fn uninstall(ctx: &egui::Context, app: InstalledApp) {
    let trash = app.to_trash();
    model().busy.insert(app.id.clone(), if trash { "Moving to the Trash" } else { "Uninstalling" }.into());
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = be().uninstall(&app);
        let still = be().scan().iter().any(|a| a.id == app.id);
        let mut m = model();
        m.busy.remove(&app.id);
        match r {
            Err(e) if trash => toast(&mut m, format!("Couldn't move {} to the Trash: {e}", app.name), true),
            Err(e) => toast(&mut m, format!("Couldn't uninstall {}: {e}", app.name), true),
            Ok(()) if still => toast(&mut m, format!("{} is still installed", app.name), true),
            Ok(()) => {
                m.apps.retain(|a| a.id != app.id);
                m.updates.retain(|u| !u.name.eq_ignore_ascii_case(&app.name) && !(MAC && u.id == app.uninstall));
                let msg = if trash { format!("Moved {} to the Trash", app.name) } else { format!("Uninstalled {}", app.name) };
                toast(&mut m, msg, false);
            }
        }
        drop(m);
        ctx.request_repaint();
    });
}

pub fn upgrade(ctx: &egui::Context, update: Option<Update>) {
    let key = update.as_ref().map(|u| u.id.clone()).unwrap_or_else(|| "all".into());
    model().busy.insert(key.clone(), "Updating".into());
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = be().upgrade(update.as_ref().map(|u| u.id.as_str()));
        {
            let mut m = model();
            m.busy.remove(&key);
            match (&r, &update) {
                (Ok(()), Some(u)) => toast(&mut m, format!("Updated {} to {}", u.name, u.available), false),
                (Ok(()), None) => toast(&mut m, "Updated everything", false),
                (Err(e), _) => toast(&mut m, e.clone(), true),
            }
        }
        ctx.request_repaint();
        check(&ctx, false);
        load_apps(&ctx);
    });
}

pub fn open(app: &InstalledApp) {
    if let Err(e) = be().open(app) {
        toast(&mut model(), e, true);
    }
}

pub fn reveal(path: &str) {
    be().reveal(path);
}

pub fn open_store_updates() {
    be().open_url(if MAC { "macappstore://showUpdatesPage" } else { "ms-windows-store://downloadsandupdates" });
}

pub fn open_folder(path: &str) {
    be().open_url(path);
}

mod mock {
    use super::*;
    use std::collections::HashSet;
    use std::time::Duration;

    pub struct Mock;

    fn removed() -> &'static Mutex<HashSet<String>> {
        static R: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
        R.get_or_init(Default::default)
    }

    const H: u64 = 3600;
    const D: u64 = 86400;

    #[allow(clippy::type_complexity)]
    const APPS: &[(&str, &str, &str, &str, Source, &str, f64, Option<u64>)] = &[
        ("7-Zip 24.08 (x64)", "24.08", "Igor Pavlov", "7-Zip", Source::Direct, "x64", 5.9, Some(9 * D)),
        (
            "Calculator",
            "11.2405.2.0",
            "Microsoft Corporation",
            "Microsoft.WindowsCalculator_8wekyb3d8bbwe",
            Source::Store,
            "x64",
            31.4,
            Some(2 * D),
        ),
        ("Discord", "1.0.9172", "Discord Inc.", "Discord", Source::Direct, "x64", 402.0, Some(3 * H)),
        ("Git", "2.47.0", "The Git Development Community", "Git_is1", Source::Direct, "x64", 336.0, Some(40 * 60)),
        ("Google Chrome", "131.0.6778.86", "Google LLC", "Google Chrome", Source::Direct, "x64", 712.0, Some(6 * H)),
        ("Microsoft Edge", "131.0.2903.86", "Microsoft Corporation", "Microsoft Edge", Source::System, "x64", 655.0, Some(D)),
        (
            "Microsoft Teams",
            "24295.605.3225.8804",
            "Microsoft Corporation",
            "MSTeams_8wekyb3d8bbwe",
            Source::Store,
            "x64",
            548.0,
            Some(25 * 60),
        ),
        (
            "Microsoft Visual C++ 2015-2022 Redistributable (x86)",
            "14.40.33810.0",
            "Microsoft Corporation",
            "{5d1ffbf9-ed34-4d1b-a62d-1ec88a1a0c9d}",
            Source::Direct,
            "x86",
            20.1,
            None,
        ),
        ("Notepad++ (32-bit x86)", "8.6.9", "Notepad++ Team", "Notepad++", Source::Direct, "x86", 14.6, Some(17 * D)),
        (
            "NVIDIA app",
            "11.0.1.163",
            "NVIDIA Corporation",
            "{B2FE1952-0186-46C3-BAEC-A80AA35AC5B8}_Display.NvApp",
            Source::Direct,
            "x64",
            1290.0,
            Some(5 * D),
        ),
        ("OBS Studio", "30.2.3", "OBS Project", "OBS Studio", Source::Direct, "x64", 518.0, None),
        (
            "Python 3.12.7 (64-bit)",
            "3.12.7150.0",
            "Python Software Foundation",
            "{9a2a4b8e-36e6-4fd8-a8d1-2e9e5e1e7b0f}",
            Source::Direct,
            "x64",
            104.0,
            Some(2 * H),
        ),
        ("Spotify", "1.2.52.442", "Spotify AB", "Spotify", Source::Direct, "x64", 318.0, Some(50 * 60)),
        ("Steam", "2.10.91.91", "Valve Corporation", "Steam", Source::Direct, "x86", 1840.0, Some(4 * D)),
        (
            "Visual Studio Code",
            "1.95.3",
            "Microsoft Corporation",
            "{771FD6B0-FA20-440A-A002-3B3BAC16DC50}_is1",
            Source::Direct,
            "x64",
            402.0,
            Some(12 * 60),
        ),
        ("VLC media player", "3.0.21", "VideoLAN", "VLC media player", Source::Direct, "x64", 186.0, Some(32 * D)),
        (
            "Windows Terminal",
            "1.21.3231.0",
            "Microsoft Corporation",
            "Microsoft.WindowsTerminal_8wekyb3d8bbwe",
            Source::Store,
            "x64",
            61.8,
            Some(5 * 60),
        ),
        ("WinRAR 7.01 (64-bit)", "7.01.0", "win.rar GmbH", "WinRAR archiver", Source::Direct, "x64", 9.4, Some(70 * D)),
        ("Zoom Workplace", "6.2.11", "Zoom Video Communications, Inc.", "ZoomUMX", Source::Direct, "ARM64", 276.0, None),
        (
            "Microsoft Photos",
            "2024.11100.16010.0",
            "Microsoft Corporation",
            "Microsoft.Windows.Photos_8wekyb3d8bbwe",
            Source::Store,
            "x64",
            344.0,
            Some(11 * D),
        ),
    ];

    const UPDATES: &[(&str, &str, &str, &str)] = &[
        ("Git", "Git.Git", "2.47.0", "2.47.1"),
        ("Python 3.12", "Python.Python.3.12", "3.12.7", "3.12.8"),
        ("7-Zip", "7zip.7zip", "24.08", "24.09"),
        ("Discord", "Discord.Discord", "1.0.9172", "1.0.9173"),
    ];

    fn upgraded() -> &'static Mutex<HashSet<String>> {
        static R: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
        R.get_or_init(Default::default)
    }

    impl Backend for Mock {
        fn scan(&self) -> Vec<InstalledApp> {
            std::thread::sleep(Duration::from_millis(200));
            let gone = removed().lock();
            let t = now();
            let mut v: Vec<InstalledApp> = APPS
                .iter()
                .map(|&(name, version, publisher, ident, source, arch, mb, opened)| {
                    let store = source == Source::Store;
                    let folder = name.split(' ').next().unwrap_or(name);
                    let location = if store {
                        format!(
                            r"C:\Program Files\WindowsApps\{}_{version}_{}__8wekyb3d8bbwe",
                            ident.split('_').next().unwrap_or(ident),
                            arch.to_lowercase()
                        )
                    } else if arch == "x86" {
                        format!(r"C:\Program Files (x86)\{folder}")
                    } else {
                        format!(r"C:\Program Files\{folder}")
                    };
                    InstalledApp {
                        id: format!("{}:{ident}", if store { "pkg" } else { "reg" }),
                        name: name.into(),
                        version: version.into(),
                        publisher: publisher.into(),
                        ident: ident.into(),
                        icon: format!(r"{location}\{folder}.exe"),
                        logo: String::new(),
                        launch: String::new(),
                        uninstall: String::new(),
                        location,
                        estimated: Some((mb * 1024.0 * 1024.0) as u64),
                        size: None,
                        last_opened: opened.map(|o| t - o),
                        installed: Some(t - 90 * D),
                        source,
                        arch: arch.into(),
                    }
                })
                .filter(|a| !gone.contains(&a.id))
                .collect();
            v.sort_by_key(|a| a.name.to_lowercase());
            v
        }

        fn measure(&self, app: &InstalledApp) -> Option<u64> {
            std::thread::sleep(Duration::from_millis(40));
            app.estimated
        }

        fn winget(&self) -> bool {
            true
        }

        fn check_updates(&self, _refresh: bool) -> Result<Vec<Update>, String> {
            std::thread::sleep(Duration::from_millis(600));
            let done = upgraded().lock();
            Ok(UPDATES
                .iter()
                .filter(|u| !done.contains(u.1))
                .map(|&(name, id, installed, available)| Update {
                    name: name.into(),
                    id: id.into(),
                    installed: installed.into(),
                    available: available.into(),
                    source: "winget".into(),
                    desc: String::new(),
                })
                .collect())
        }

        fn uninstall(&self, app: &InstalledApp) -> Result<(), String> {
            std::thread::sleep(Duration::from_millis(1500));
            removed().lock().insert(app.id.clone());
            Ok(())
        }

        fn upgrade(&self, id: Option<&str>) -> Result<(), String> {
            std::thread::sleep(Duration::from_millis(1500));
            let mut done = upgraded().lock();
            match id {
                Some(id) => {
                    done.insert(id.to_string());
                }
                None => done.extend(UPDATES.iter().map(|u| u.1.to_string())),
            }
            Ok(())
        }

        fn open(&self, _app: &InstalledApp) -> Result<(), String> {
            Ok(())
        }

        fn reveal(&self, _path: &str) {}

        fn open_url(&self, _url: &str) {}
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::Command;
    use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS};
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_DWORD, REG_EXPAND_SZ, REG_SAM_FLAGS,
        REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
    use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, PWSTR};

    pub struct Windows;

    fn dir_size(path: &std::path::Path) -> u64 {
        let mut total = 0;
        let mut stack = vec![path.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let Ok(md) = e.metadata() else { continue };
                if md.file_type().is_symlink() {
                    continue;
                }
                if md.is_dir() {
                    stack.push(e.path());
                } else {
                    total += md.len();
                }
            }
        }
        total
    }

    const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    const NO_WINDOW: u32 = 0x0800_0000;

    struct Key(HKEY);

    impl Drop for Key {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }

    impl Key {
        fn open(root: HKEY, path: &str, view: REG_SAM_FLAGS) -> Option<Key> {
            let mut h = HKEY::default();
            let r = unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ | view, &mut h) };
            (r == ERROR_SUCCESS).then_some(Key(h))
        }

        fn sub(&self, name: &str) -> Option<Key> {
            Key::open(self.0, name, REG_SAM_FLAGS(0))
        }

        fn subkeys(&self) -> Vec<String> {
            let mut out = vec![];
            for i in 0.. {
                let mut buf = [0u16; 512];
                let mut len = buf.len() as u32;
                let r = unsafe { RegEnumKeyExW(self.0, i, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None) };
                if r != ERROR_SUCCESS {
                    break;
                }
                out.push(String::from_utf16_lossy(&buf[..len as usize]));
            }
            out
        }

        fn raw(&self, name: &str) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
            let n = HSTRING::from(name);
            let mut ty = REG_VALUE_TYPE::default();
            let mut len = 0u32;
            unsafe {
                if RegQueryValueExW(self.0, &n, None, Some(&mut ty), None, Some(&mut len)) != ERROR_SUCCESS {
                    return None;
                }
                let mut buf = vec![0u8; len as usize + 2];
                if RegQueryValueExW(self.0, &n, None, Some(&mut ty), Some(buf.as_mut_ptr()), Some(&mut len)) != ERROR_SUCCESS {
                    return None;
                }
                buf.truncate(len as usize);
                Some((ty, buf))
            }
        }

        fn string(&self, name: &str) -> String {
            match self.raw(name) {
                Some((ty, b)) if ty == REG_SZ || ty == REG_EXPAND_SZ => {
                    let w: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|&c| c != 0).collect();
                    let s = String::from_utf16_lossy(&w).trim().to_string();
                    if ty == REG_EXPAND_SZ { expand(&s) } else { s }
                }
                Some((ty, b)) if ty == REG_DWORD && b.len() >= 4 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]).to_string(),
                _ => String::new(),
            }
        }

        fn dword(&self, name: &str) -> Option<u32> {
            match self.raw(name) {
                Some((ty, b)) if ty == REG_DWORD && b.len() >= 4 => Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
                Some((ty, _)) if ty == REG_SZ => self.string(name).parse().ok(),
                _ => None,
            }
        }

        fn values(&self) -> Vec<(String, Vec<u8>)> {
            let mut out = vec![];
            for i in 0.. {
                let mut name = vec![0u16; 1024];
                let mut nlen = name.len() as u32;
                let mut data = vec![0u8; 512];
                let mut dlen = data.len() as u32;
                let r = unsafe {
                    RegEnumValueW(
                        self.0,
                        i,
                        Some(PWSTR(name.as_mut_ptr())),
                        &mut nlen,
                        None,
                        None,
                        Some(data.as_mut_ptr()),
                        Some(&mut dlen),
                    )
                };
                if r != ERROR_SUCCESS {
                    break;
                }
                data.truncate(dlen as usize);
                out.push((String::from_utf16_lossy(&name[..nlen as usize]), data));
            }
            out
        }
    }

    fn expand(s: &str) -> String {
        let mut out = String::new();
        let mut rest = s;
        while let Some(a) = rest.find('%') {
            out.push_str(&rest[..a]);
            let after = &rest[a + 1..];
            match after.find('%') {
                Some(b) => {
                    let var = &after[..b];
                    match std::env::var(var) {
                        Ok(v) if !var.is_empty() => out.push_str(&v),
                        _ => {
                            out.push('%');
                            out.push_str(var);
                            out.push('%');
                        }
                    }
                    rest = &after[b + 1..];
                }
                None => {
                    out.push_str(&rest[a..]);
                    rest = "";
                }
            }
        }
        out.push_str(rest);
        out
    }

    fn unquote(s: &str) -> String {
        s.trim().trim_matches('"').trim().to_string()
    }

    fn icon_path(display_icon: &str) -> String {
        let s = display_icon.trim();
        let s = match s.rfind(',') {
            Some(i) if s[i + 1..].trim().trim_start_matches('-').chars().all(|c| c.is_ascii_digit()) => &s[..i],
            _ => s,
        };
        unquote(s)
    }

    fn is_uninstaller(path: &str) -> bool {
        let f = Path::new(path).file_name().map(|f| f.to_string_lossy().to_lowercase()).unwrap_or_default();
        f.starts_with("unins") || f.contains("uninstall") || f.contains("setup") || f == "update.exe" || f.starts_with("msiexec")
    }

    fn find_exe(dir: &str, name: &str) -> String {
        let words: Vec<String> =
            name.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 1).map(String::from).collect();
        let mut best: Option<(i64, String)> = None;
        for sub in ["", "bin"] {
            let Ok(rd) = std::fs::read_dir(Path::new(dir).join(sub)) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) {
                    continue;
                }
                let ps = p.to_string_lossy().to_string();
                if is_uninstaller(&ps) {
                    continue;
                }
                let stem = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
                let size = e.metadata().map(|m| m.len()).unwrap_or(0) as i64;
                let score = words.iter().filter(|w| stem.contains(w.as_str())).count() as i64 * (1 << 40) + size;
                if best.as_ref().is_none_or(|b| score > b.0) {
                    best = Some((score, ps));
                }
            }
        }
        best.map(|b| b.1).unwrap_or_default()
    }

    fn pe_arch(path: &str) -> Option<&'static str> {
        use std::io::Read;
        let mut f = std::fs::File::open(path).ok()?;
        let mut buf = vec![0u8; 4096];
        let n = f.read(&mut buf).ok()?;
        buf.truncate(n);
        let off = u32::from_le_bytes(buf.get(0x3C..0x40)?.try_into().ok()?) as usize;
        if buf.get(off..off + 4)? != b"PE\0\0" {
            return None;
        }
        match u16::from_le_bytes(buf.get(off + 4..off + 6)?.try_into().ok()?) {
            0x014C => Some("x86"),
            0x8664 => Some("x64"),
            0xAA64 => Some("ARM64"),
            0x01C4 => Some("ARM"),
            _ => None,
        }
    }

    fn date(s: &str) -> Option<u64> {
        let s = s.trim();
        if s.len() != 8 || !s.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let (y, m, d): (i64, i64, i64) = (s[..4].parse().ok()?, s[4..6].parse().ok()?, s[6..].parse().ok()?);
        if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
            return None;
        }
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        let days = era * 146097 + doe - 719468;
        (days > 0).then_some(days as u64 * 86400)
    }

    fn filetime(ft: u64) -> Option<u64> {
        (ft > 116_444_736_000_000_000).then(|| ft / 10_000_000 - 11_644_473_600)
    }

    fn rot13(s: &str) -> String {
        s.chars()
            .map(|c| match c {
                'a'..='m' | 'A'..='M' => (c as u8 + 13) as char,
                'n'..='z' | 'N'..='Z' => (c as u8 - 13) as char,
                _ => c,
            })
            .collect()
    }

    fn user_assist() -> Vec<(String, u64)> {
        let folders = [
            ("{6D809377-6AF0-444B-8957-A3773F02200E}", std::env::var("ProgramW6432").or_else(|_| std::env::var("ProgramFiles"))),
            ("{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}", std::env::var("ProgramFiles(x86)")),
            ("{F38BF404-1D43-42F2-9305-67DE0B28FC23}", std::env::var("SystemRoot")),
            ("{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}", std::env::var("SystemRoot").map(|s| format!(r"{s}\System32"))),
        ];
        let Some(k) = Key::open(
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\Count",
            REG_SAM_FLAGS(0),
        ) else {
            return vec![];
        };
        k.values()
            .into_iter()
            .filter_map(|(name, data)| {
                let ft = u64::from_le_bytes(data.get(60..68)?.try_into().ok()?);
                let at = filetime(ft)?;
                let mut path = rot13(&name);
                for (guid, dir) in &folders {
                    if let (Some(rest), Ok(dir)) = (path.strip_prefix(guid), dir) {
                        path = format!("{dir}{rest}");
                        break;
                    }
                }
                Some((path.to_lowercase(), at))
            })
            .collect()
    }

    fn last_opened(assist: &[(String, u64)], prefixes: &[String]) -> Option<u64> {
        assist.iter().filter(|(p, _)| prefixes.iter().any(|x| !x.is_empty() && p.starts_with(x.as_str()))).map(|(_, t)| *t).max()
    }

    fn measurable(dir: &str) -> bool {
        let p = Path::new(dir);
        if !p.is_dir() {
            return false;
        }
        let norm = |s: &str| s.trim_end_matches('\\').to_lowercase();
        let d = norm(dir);
        let mut roots: Vec<String> =
            ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData", "SystemRoot", "USERPROFILE", "APPDATA", "LOCALAPPDATA"]
                .iter()
                .filter_map(|v| std::env::var(v).ok())
                .map(|s| norm(&s))
                .collect();
        if let Ok(l) = std::env::var("LOCALAPPDATA") {
            roots.push(norm(&format!(r"{l}\Programs")));
        }
        if let Ok(a) = std::env::var("APPDATA") {
            roots.push(norm(&a).trim_end_matches("\\roaming").to_string());
        }
        p.components().count() > 2 && !roots.contains(&d)
    }

    fn registry_apps(assist: &[(String, u64)]) -> Vec<InstalledApp> {
        let views: [(HKEY, REG_SAM_FLAGS, &str, &str); 3] = [
            (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY, "hklm64", "x64"),
            (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY, "hklm32", "x86"),
            (HKEY_CURRENT_USER, REG_SAM_FLAGS(0), "hkcu", ""),
        ];
        let mut out: Vec<InstalledApp> = vec![];
        let mut seen: HashMap<String, usize> = HashMap::new();
        for (root, view, hive, hint) in views {
            let Some(base) = Key::open(root, UNINSTALL, view) else { continue };
            for name in base.subkeys() {
                let Some(k) = base.sub(&name) else { continue };
                let display = k.string("DisplayName");
                let uninstall = k.string("UninstallString");
                if display.is_empty()
                    || uninstall.is_empty()
                    || k.dword("SystemComponent") == Some(1)
                    || !k.string("ParentKeyName").is_empty()
                    || matches!(k.string("ReleaseType").as_str(), "Update" | "Hotfix" | "Security Update" | "Service Pack")
                {
                    continue;
                }
                let msi = k.dword("WindowsInstaller") == Some(1) && name.starts_with('{');
                let icon = icon_path(&k.string("DisplayIcon"));
                let mut location = unquote(&k.string("InstallLocation")).trim_end_matches('\\').to_string();
                let icon_ok = !icon.is_empty() && Path::new(&icon).is_file();
                let mut exe =
                    if icon_ok && icon.to_lowercase().ends_with(".exe") && !is_uninstaller(&icon) { icon.clone() } else { String::new() };
                if location.is_empty() && !exe.is_empty() {
                    location = Path::new(&exe).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
                }
                if exe.is_empty() && !location.is_empty() {
                    exe = find_exe(&location, &display);
                }
                let arch = (if exe.is_empty() { None } else { pe_arch(&exe) })
                    .map(String::from)
                    .unwrap_or_else(|| if hint.is_empty() { "-".into() } else { hint.into() });
                let mut prefixes = vec![exe.to_lowercase()];
                if !location.is_empty() && measurable(&location) {
                    prefixes.push(format!("{}\\", location.to_lowercase()));
                }
                let app = InstalledApp {
                    id: format!("reg:{hive}:{name}"),
                    version: k.string("DisplayVersion"),
                    publisher: k.string("Publisher"),
                    ident: name.clone(),
                    icon: if icon_ok { icon } else { exe.clone() },
                    logo: String::new(),
                    launch: exe,
                    uninstall: if msi { format!("msiexec.exe /x {name}") } else { uninstall },
                    estimated: k.dword("EstimatedSize").filter(|&kb| kb > 0).map(|kb| kb as u64 * 1024),
                    size: None,
                    last_opened: last_opened(assist, &prefixes),
                    installed: date(&k.string("InstallDate")),
                    source: if k.dword("NoRemove") == Some(1) { Source::System } else { Source::Direct },
                    arch,
                    location,
                    name: display,
                };
                let dedupe = format!("{}|{}", app.name.to_lowercase(), app.version);
                match seen.get(&dedupe) {
                    Some(&i) => {
                        if out[i].launch.is_empty() && !app.launch.is_empty() {
                            out[i] = app;
                        }
                    }
                    None => {
                        seen.insert(dedupe, out.len());
                        out.push(app);
                    }
                }
            }
        }
        out
    }

    fn attr(tag: &str, name: &str) -> Option<String> {
        let mut from = 0;
        while let Some(i) = tag[from..].find(name) {
            let at = from + i;
            let ok_before = at == 0 || tag.as_bytes()[at - 1].is_ascii_whitespace();
            let rest = &tag[at + name.len()..];
            if ok_before && let Some(r) = rest.trim_start().strip_prefix('=') {
                let r = r.trim_start();
                let q = r.chars().next()?;
                if q == '"' || q == '\'' {
                    let body = &r[1..];
                    return body.find(q).map(|e| body[..e].to_string());
                }
            }
            from = at + name.len();
        }
        None
    }

    struct Manifest {
        app_id: String,
        logo: String,
    }

    fn manifest(dir: &str) -> Option<Manifest> {
        let xml = std::fs::read_to_string(Path::new(dir).join("AppxManifest.xml")).ok()?;
        let mut from = 0;
        while let Some(i) = xml[from..].find("<Application ") {
            let start = from + i;
            let end = xml[start..].find("</Application>").map(|e| start + e).unwrap_or(xml.len());
            let block = &xml[start..end];
            from = end;
            let head = &block[..block.find('>').unwrap_or(block.len())];
            let Some(id) = attr(head, "Id") else { continue };
            let Some(v) = block.find("VisualElements") else { continue };
            let ve = &block[v..];
            let ve = &ve[..ve.find('>').unwrap_or(ve.len())];
            if attr(ve, "AppListEntry").is_some_and(|s| s.eq_ignore_ascii_case("none")) {
                continue;
            }
            let logo = attr(ve, "Square44x44Logo").or_else(|| attr(ve, "Square150x150Logo")).unwrap_or_default();
            return Some(Manifest { app_id: id, logo: resolve_logo(dir, &logo) });
        }
        None
    }

    fn resolve_logo(dir: &str, rel: &str) -> String {
        if rel.is_empty() {
            return String::new();
        }
        let full = Path::new(dir).join(rel.replace('/', "\\"));
        let (Some(parent), Some(stem)) = (full.parent(), full.file_stem().map(|s| s.to_string_lossy().to_lowercase())) else {
            return String::new();
        };
        let mut best: Option<(i32, String)> = None;
        if let Ok(rd) = std::fs::read_dir(parent) {
            for e in rd.flatten() {
                let f = e.file_name().to_string_lossy().to_lowercase();
                if !f.ends_with(".png") || !(f == format!("{stem}.png") || f.starts_with(&format!("{stem}."))) || f.contains("contrast-") {
                    continue;
                }
                let mut score = 0;
                if let Some(i) = f.find("targetsize-") {
                    let n: i32 = f[i + 11..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0);
                    score += 200 - (n - 64).abs();
                    if f.contains("altform-unplated") {
                        score += 100;
                    }
                    if f.contains("lightunplated") {
                        score -= 50;
                    }
                } else if let Some(i) = f.find("scale-") {
                    let n: i32 = f[i + 6..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0);
                    score += 100 - (n - 200).abs() / 10;
                } else {
                    score += 50;
                }
                if best.as_ref().is_none_or(|b| score > b.0) {
                    best = Some((score, e.path().to_string_lossy().to_string()));
                }
            }
        }
        best.map(|b| b.1).unwrap_or_default()
    }

    fn package_apps(assist: &[(String, u64)]) -> Vec<InstalledApp> {
        use windows::ApplicationModel::PackageSignatureKind;
        use windows::Management::Deployment::PackageManager;
        let mut out = vec![];
        let Ok(pm) = PackageManager::new() else { return out };
        let Ok(list) = pm.FindPackagesByUserSecurityId(&HSTRING::new()) else { return out };
        for p in list {
            let skip = p.IsFramework().unwrap_or(true) || p.IsResourcePackage().unwrap_or(true) || p.IsBundle().unwrap_or(false);
            let sig = p.SignatureKind().unwrap_or(PackageSignatureKind::System);
            if skip || sig == PackageSignatureKind::System {
                continue;
            }
            let Ok(id) = p.Id() else { continue };
            let family = id.FamilyName().map(|s| s.to_string_lossy()).unwrap_or_default();
            let full = id.FullName().map(|s| s.to_string_lossy()).unwrap_or_default();
            let dir = p.InstalledPath().map(|s| s.to_string_lossy()).unwrap_or_default();
            let Some(m) = manifest(&dir) else { continue };
            let name = p.DisplayName().map(|s| s.to_string_lossy()).unwrap_or_default();
            if name.is_empty() || name.starts_with("ms-resource:") {
                continue;
            }
            let v = id.Version().unwrap_or_default();
            let arch = match full.split('_').nth(2).unwrap_or("").to_ascii_lowercase().as_str() {
                "x64" => "x64",
                "x86" => "x86",
                "arm64" => "ARM64",
                "arm" => "ARM",
                "neutral" => "Neutral",
                _ => "-",
            };
            let aumid = format!("{family}!{}", m.app_id);
            out.push(InstalledApp {
                id: format!("pkg:{family}"),
                name,
                version: format!("{}.{}.{}.{}", v.Major, v.Minor, v.Build, v.Revision),
                publisher: p.PublisherDisplayName().map(|s| s.to_string_lossy()).unwrap_or_default(),
                ident: family.clone(),
                location: dir,
                icon: String::new(),
                logo: m.logo,
                launch: format!(r"shell:AppsFolder\{aumid}"),
                uninstall: full,
                estimated: None,
                size: None,
                last_opened: last_opened(assist, &[format!("{}!", family.to_lowercase())]),
                installed: p.InstalledDate().ok().and_then(|d| filetime(d.universal_time as u64)),
                source: if sig == PackageSignatureKind::Store { Source::Store } else { Source::Direct },
                arch: arch.into(),
            });
        }
        out
    }

    fn shell(file: &str, params: &str, wait: bool) -> Result<(), String> {
        let file_w = HSTRING::from(file);
        let params_w = HSTRING::from(params);
        let verb = HSTRING::from("open");
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: if wait { SEE_MASK_NOCLOSEPROCESS } else { 0 },
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file_w.as_ptr()),
            lpParameters: if params.is_empty() { PCWSTR::null() } else { PCWSTR(params_w.as_ptr()) },
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe {
            ShellExecuteExW(&mut info).map_err(|e| e.message().to_string())?;
            if wait && !info.hProcess.is_invalid() {
                WaitForSingleObject(info.hProcess, INFINITE);
                let _ = CloseHandle(info.hProcess);
            }
        }
        Ok(())
    }

    fn split_command(s: &str) -> (String, String) {
        let s = s.trim();
        if let Some(rest) = s.strip_prefix('"')
            && let Some(end) = rest.find('"')
        {
            return (rest[..end].to_string(), rest[end + 1..].trim().to_string());
        }
        let lower = s.to_ascii_lowercase();
        if let Some(i) = lower.find(".exe") {
            return (s[..i + 4].to_string(), s[i + 4..].trim().to_string());
        }
        match s.split_once(' ') {
            Some((a, b)) => (a.to_string(), b.trim().to_string()),
            None => (s.to_string(), String::new()),
        }
    }

    fn winget(args: &[&str]) -> Result<String, String> {
        let out = Command::new("winget")
            .args(args)
            .arg("--disable-interactivity")
            .creation_flags(NO_WINDOW)
            .output()
            .map_err(|e| format!("Couldn't run winget: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        if out.status.success() {
            Ok(text)
        } else {
            let reason = text
                .lines()
                .map(|l| l.rsplit('\r').next().unwrap_or(l).trim())
                .rfind(|l| l.chars().any(|c| c.is_alphabetic()))
                .map(String::from)
                .unwrap_or_else(|| format!("winget exited with {}", out.status.code().unwrap_or(-1)));
            Err(reason)
        }
    }

    pub(super) fn parse_table(text: &str) -> Vec<Update> {
        let lines: Vec<&str> = text.lines().map(|l| l.rsplit('\r').next().unwrap_or(l)).collect();
        let Some(dash) = lines.iter().position(|l| l.trim().len() > 10 && l.trim().chars().all(|c| c == '-')) else {
            return vec![];
        };
        let Some(header) = dash.checked_sub(1).map(|i| lines[i]) else { return vec![] };
        let chars: Vec<char> = header.chars().collect();
        let mut cols = vec![];
        for (i, c) in chars.iter().enumerate() {
            if !c.is_whitespace() && (i == 0 || chars[i - 1].is_whitespace()) {
                cols.push(i);
            }
        }
        if cols.len() < 4 {
            return vec![];
        }
        let mut out = vec![];
        for line in &lines[dash + 1..] {
            let lc: Vec<char> = line.chars().collect();
            if lc.len() <= cols[3] || line.trim().is_empty() {
                break;
            }
            let cell = |k: usize| -> String {
                let a = cols[k].min(lc.len());
                let b = cols.get(k + 1).copied().unwrap_or(lc.len()).min(lc.len());
                lc[a..b].iter().collect::<String>().trim().to_string()
            };
            let id = cell(1);
            if id.is_empty() || id.contains(' ') {
                continue;
            }
            out.push(Update {
                name: cell(0).trim_end_matches('\u{2026}').to_string(),
                id,
                installed: cell(2),
                available: cell(3),
                source: if cols.len() > 4 { cell(4) } else { String::new() },
                desc: String::new(),
            });
        }
        out
    }

    fn com() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
    }

    impl Backend for Windows {
        fn scan(&self) -> Vec<InstalledApp> {
            com();
            let assist = user_assist();
            let mut v = registry_apps(&assist);
            v.extend(package_apps(&assist));
            v.sort_by_key(|a| a.name.to_lowercase());
            v
        }

        fn measure(&self, app: &InstalledApp) -> Option<u64> {
            if app.location.is_empty() || !measurable(&app.location) {
                return app.estimated;
            }
            let n = dir_size(Path::new(&app.location));
            if n == 0 { app.estimated } else { Some(n) }
        }

        fn winget(&self) -> bool {
            Command::new("winget").arg("--version").creation_flags(NO_WINDOW).output().is_ok_and(|o| o.status.success())
        }

        fn check_updates(&self, _refresh: bool) -> Result<Vec<Update>, String> {
            let text = winget(&["upgrade"])?;
            Ok(parse_table(&text))
        }

        fn uninstall(&self, app: &InstalledApp) -> Result<(), String> {
            if app.packaged() {
                com();
                use windows::Management::Deployment::PackageManager;
                let pm = PackageManager::new().map_err(|e| e.message().to_string())?;
                let op = pm.RemovePackageAsync(&HSTRING::from(app.uninstall.as_str())).map_err(|e| e.message().to_string())?;
                let r = op.join().map_err(|e| e.message().to_string())?;
                let code = r.ExtendedErrorCode().map(|c| c.0).unwrap_or(0);
                if code != 0 {
                    return Err(r.ErrorText().map(|s| s.to_string_lossy()).unwrap_or_else(|_| format!("error {code:#x}")));
                }
                return Ok(());
            }
            let (file, params) = split_command(&app.uninstall);
            shell(&file, &params, true)?;
            let key = app.id.splitn(3, ':').nth(2).unwrap_or_default().to_string();
            let start = std::time::Instant::now();
            while start.elapsed().as_secs() < 120 {
                let present =
                    [(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY), (HKEY_CURRENT_USER, REG_SAM_FLAGS(0))]
                        .iter()
                        .any(|(root, view)| Key::open(*root, &format!(r"{UNINSTALL}\{key}"), *view).is_some());
                if !present {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
            Ok(())
        }

        fn upgrade(&self, id: Option<&str>) -> Result<(), String> {
            match id {
                Some(id) => match id.strip_suffix('\u{2026}') {
                    Some(prefix) => winget(&["upgrade", "--id", prefix, "--silent"]),
                    None => winget(&["upgrade", "--id", id, "--exact", "--silent"]),
                },
                None => winget(&["upgrade", "--all", "--silent"]),
            }
            .map(|_| ())
        }

        fn open(&self, app: &InstalledApp) -> Result<(), String> {
            if app.launch.is_empty() {
                return Err(format!("{} has no program to open", app.name));
            }
            if app.packaged() { shell("explorer.exe", &app.launch, false) } else { shell(&app.launch, "", false) }
        }

        fn reveal(&self, path: &str) {
            if Path::new(path).is_file() {
                let _ = shell("explorer.exe", &format!("/select,\"{path}\""), false);
            } else {
                let _ = shell(path, "", false);
            }
        }

        fn open_url(&self, url: &str) {
            let _ = shell(url, "", false);
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::io::Read;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    pub struct Mac;

    type CFTypeRef = *const c_void;

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        #[allow(non_upper_case_globals)]
        static kMDItemLastUsedDate: CFTypeRef;
        fn MDItemCreate(alloc: CFTypeRef, path: CFTypeRef) -> CFTypeRef;
        fn MDItemCopyAttribute(item: CFTypeRef, name: CFTypeRef) -> CFTypeRef;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithBytes(alloc: CFTypeRef, bytes: *const u8, len: isize, encoding: u32, external: u8) -> CFTypeRef;
        fn CFGetTypeID(cf: CFTypeRef) -> usize;
        fn CFDateGetTypeID() -> usize;
        fn CFDateGetAbsoluteTime(date: CFTypeRef) -> f64;
        fn CFRelease(cf: CFTypeRef);
    }

    fn last_used(path: &str) -> Option<u64> {
        unsafe {
            let s = CFStringCreateWithBytes(std::ptr::null(), path.as_ptr(), path.len() as isize, 0x0800_0100, 0);
            if s.is_null() {
                return None;
            }
            let item = MDItemCreate(std::ptr::null(), s);
            CFRelease(s);
            if item.is_null() {
                return None;
            }
            let v = MDItemCopyAttribute(item, kMDItemLastUsedDate);
            CFRelease(item);
            if v.is_null() {
                return None;
            }
            let at = (CFGetTypeID(v) == CFDateGetTypeID()).then(|| CFDateGetAbsoluteTime(v));
            CFRelease(v);
            at.map(|t| (t + 978_307_200.0).max(0.0) as u64)
        }
    }

    fn children(dir: &str) -> Vec<String> {
        let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
        let mut v: Vec<String> =
            rd.flatten().map(|e| e.path().to_string_lossy().into_owned()).filter(|p| !p.ends_with("/.DS_Store")).collect();
        v.sort();
        v
    }

    fn app_paths() -> Vec<String> {
        let home = dirs::home_dir().map(|h| h.join("Applications").to_string_lossy().into_owned()).unwrap_or_default();
        let mut paths = vec![];
        for dir in ["/Applications", "/Applications/Utilities", home.as_str()] {
            if dir.is_empty() {
                continue;
            }
            let kids = children(dir);
            paths.extend(kids.iter().filter(|p| p.ends_with(".app")).cloned());
            if dir != "/Applications" {
                continue;
            }
            for sub in kids.iter().filter(|p| !p.ends_with(".app") && !p.ends_with("Utilities") && Path::new(p).is_dir()) {
                paths.extend(children(sub).into_iter().filter(|p| p.ends_with(".app")));
            }
        }
        paths
    }

    fn plist_string(d: &plist::Dictionary, k: &str) -> String {
        d.get(k).and_then(|v| v.as_string()).unwrap_or_default().trim().to_string()
    }

    const CPU_X86_64: u32 = 0x0100_0007;
    const CPU_ARM64: u32 = 0x0100_000C;

    fn cpu_types(exe: &Path) -> Vec<u32> {
        let mut buf = vec![0u8; 4096];
        let Ok(mut f) = std::fs::File::open(exe) else { return vec![] };
        let n = f.read(&mut buf).unwrap_or(0);
        buf.truncate(n);
        let be = |o: usize| buf.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
        let le = |o: usize| buf.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        match be(0) {
            Some(m @ (0xCAFE_BABE | 0xCAFE_BABF)) => {
                let step = if m == 0xCAFE_BABF { 32 } else { 20 };
                let count = be(4).unwrap_or(0).min(64) as usize;
                (0..count).filter_map(|i| be(8 + i * step)).collect()
            }
            Some(0xFEED_FACE | 0xFEED_FACF) => be(4).into_iter().collect(),
            _ => match le(0) {
                Some(0xFEED_FACE | 0xFEED_FACF) => le(4).into_iter().collect(),
                _ => vec![],
            },
        }
    }

    fn arch(bundle: &str, d: Option<&plist::Dictionary>) -> String {
        let exe = d.map(|d| plist_string(d, "CFBundleExecutable")).unwrap_or_default();
        let cpus = if exe.is_empty() { vec![] } else { cpu_types(&Path::new(bundle).join("Contents/MacOS").join(exe)) };
        let (arm, x86) = (cpus.contains(&CPU_ARM64), cpus.contains(&CPU_X86_64));
        match (arm, x86) {
            (true, true) => "Universal",
            (true, false) => "Apple silicon",
            (false, true) => "Intel",
            _ => "-",
        }
        .into()
    }

    fn read_app(path: &str) -> Option<InstalledApp> {
        if !Path::new(path).is_dir() {
            return None;
        }
        let d = crate::data::macos::info_plist(path);
        let get = |k: &str| d.as_ref().map(|d| plist_string(d, k)).unwrap_or_default();
        let name = Path::new(path).file_name()?.to_string_lossy().replace(".app", "");
        let bid = get("CFBundleIdentifier");
        let source = if Path::new(path).join("Contents/_MASReceipt/receipt").exists() {
            Source::Store
        } else if bid.starts_with("com.apple.") {
            Source::System
        } else {
            Source::Direct
        };
        Some(InstalledApp {
            id: path.to_string(),
            name,
            version: get("CFBundleShortVersionString"),
            publisher: String::new(),
            ident: bid,
            location: path.to_string(),
            icon: path.to_string(),
            logo: String::new(),
            launch: path.to_string(),
            uninstall: String::new(),
            estimated: None,
            size: None,
            last_opened: last_used(path),
            installed: None,
            source,
            arch: arch(path, d.as_ref()),
        })
    }

    fn measure(path: &Path) -> u64 {
        let Ok(root) = std::fs::symlink_metadata(path) else { return 0 };
        let dev = root.dev();
        let mut total = 0;
        let mut stack = vec![path.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let Ok(md) = e.metadata() else { continue };
                if md.is_dir() {
                    if md.dev() == dev {
                        stack.push(e.path());
                    }
                } else {
                    total += md.blocks() * 512;
                }
            }
        }
        total
    }

    fn which(tool: &str) -> Option<String> {
        let home = dirs::home_dir().map(|h| h.to_string_lossy().into_owned()).unwrap_or_default();
        let dirs = [
            "/opt/homebrew/bin".to_string(),
            "/usr/local/bin".into(),
            "/usr/bin".into(),
            "/bin".into(),
            "/usr/sbin".into(),
            "/sbin".into(),
            format!("{home}/.local/bin"),
            format!("{home}/.cargo/bin"),
        ];
        dirs.iter()
            .map(|d| format!("{d}/{tool}"))
            .find(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
    }

    struct Output {
        ok: bool,
        code: i32,
        out: String,
        err: String,
    }

    fn run(cmd: &str, args: &[&str], cleanup: bool, timeout: u64) -> Result<Output, String> {
        let mut c = Command::new(cmd);
        c.args(args).env("HOMEBREW_NO_AUTO_UPDATE", "1").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if cleanup {
            c.env("HOMEBREW_NO_INSTALL_CLEANUP", "1");
        }
        let mut child = c.spawn().map_err(|e| format!("Couldn't run {cmd}: {e}"))?;
        let pipe = |r: Option<Box<dyn Read + Send>>| {
            std::thread::spawn(move || {
                let mut s = String::new();
                if let Some(mut r) = r {
                    let _ = r.read_to_string(&mut s);
                }
                s
            })
        };
        let out = pipe(child.stdout.take().map(|r| Box::new(r) as Box<dyn Read + Send>));
        let err = pipe(child.stderr.take().map(|r| Box::new(r) as Box<dyn Read + Send>));
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) if start.elapsed().as_secs() < timeout => std::thread::sleep(Duration::from_millis(100)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
            }
        };
        let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
        Ok(Output { ok: status.is_some_and(|s| s.success()), code: status.and_then(|s| s.code()).unwrap_or(-1), out, err })
    }

    fn brew(args: &[&str], cleanup: bool, timeout: u64) -> Result<Output, String> {
        let path = which("brew").ok_or("Homebrew is not installed")?;
        run(&path, args, cleanup, timeout)
    }

    fn brew_change(args: &[&str]) -> Result<(), String> {
        let r = brew(args, true, 1800)?;
        if r.ok {
            return Ok(());
        }
        Err(r
            .err
            .lines()
            .map(str::trim)
            .rfind(|l| !l.is_empty())
            .map(String::from)
            .unwrap_or_else(|| format!("brew exited with {}", r.code)))
    }

    #[derive(Default)]
    struct Brew {
        casks: Vec<(String, String)>,
        cask_tokens: HashSet<String>,
    }

    fn brew_state() -> &'static Mutex<Brew> {
        static B: OnceLock<Mutex<Brew>> = OnceLock::new();
        B.get_or_init(Default::default)
    }

    fn mark(apps: &mut [InstalledApp]) {
        let b = brew_state().lock();
        for a in apps {
            if let Some((_, token)) = b.casks.iter().find(|(name, _)| *name == a.name) {
                a.source = Source::Homebrew;
                a.uninstall = token.clone();
            }
        }
    }

    fn strings(v: &serde_json::Value) -> Vec<String> {
        v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
    }

    fn parse_brew(json: &serde_json::Value) -> (Vec<Update>, Brew) {
        let s = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string();
        let outdated = |v: &serde_json::Value| v.get("outdated").and_then(|x| x.as_bool()).unwrap_or(false);
        let mut updates = vec![];
        let mut b = Brew::default();
        for f in json.get("formulae").and_then(|x| x.as_array()).into_iter().flatten() {
            if !outdated(f) {
                continue;
            }
            let installed: Vec<String> = f
                .get("installed")
                .and_then(|x| x.as_array())
                .into_iter()
                .flatten()
                .filter_map(|i| i.get("version").and_then(|v| v.as_str()).map(String::from))
                .collect();
            let name = s(f, "name");
            updates.push(Update {
                name: name.clone(),
                id: name,
                installed: installed.join(", "),
                available: f.get("versions").map(|v| s(v, "stable")).unwrap_or_default(),
                source: "Homebrew".into(),
                desc: s(f, "desc"),
            });
        }
        for c in json.get("casks").and_then(|x| x.as_array()).into_iter().flatten() {
            let token = s(c, "token");
            let mut app = strings(c.get("name").unwrap_or(&serde_json::Value::Null)).into_iter().next().unwrap_or_else(|| token.clone());
            for art in c.get("artifacts").and_then(|x| x.as_array()).into_iter().flatten() {
                if let Some(a) = art.get("app").and_then(|x| x.as_array()).and_then(|a| a.first()).and_then(|x| x.as_str()) {
                    app = a.replace(".app", "");
                }
            }
            b.casks.push((app, token.clone()));
            b.cask_tokens.insert(token.clone());
            if outdated(c) {
                updates.push(Update {
                    name: token.clone(),
                    id: token,
                    installed: s(c, "installed"),
                    available: s(c, "version"),
                    source: "Homebrew".into(),
                    desc: s(c, "desc"),
                });
            }
        }
        updates.sort_by(|a, b| a.name.cmp(&b.name));
        (updates, b)
    }

    fn quit_running(path: &str) {
        use objc2_app_kit::NSWorkspace;
        objc2::rc::autoreleasepool(|_| {
            for app in NSWorkspace::sharedWorkspace().runningApplications().to_vec() {
                if app.bundleURL().and_then(|u| u.path()).is_some_and(|p| p.to_string() == path) {
                    app.terminate();
                }
            }
        });
    }

    fn recycle(path: &str) -> Result<(), String> {
        use objc2_foundation::{NSFileManager, NSString, NSURL};
        objc2::rc::autoreleasepool(|_| {
            let url = NSURL::fileURLWithPath(&NSString::from_str(path));
            NSFileManager::defaultManager()
                .trashItemAtURL_resultingItemURL_error(&url, None)
                .map_err(|e| e.localizedDescription().to_string())
        })
    }

    fn finder_delete(path: &str) -> bool {
        let quoted = path.replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!("tell application \"Finder\" to delete POSIX file \"{quoted}\"");
        Command::new("/usr/bin/osascript").args(["-e", &script]).output().is_ok_and(|o| o.status.success())
    }

    fn open(args: &[&str]) -> Result<(), String> {
        let o = Command::new("/usr/bin/open").args(args).output().map_err(|e| e.to_string())?;
        if o.status.success() {
            return Ok(());
        }
        let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
        Err(if err.is_empty() { format!("open exited with {}", o.status.code().unwrap_or(-1)) } else { err })
    }

    static CHECKED: AtomicBool = AtomicBool::new(false);

    impl Backend for Mac {
        fn scan(&self) -> Vec<InstalledApp> {
            let mut v: Vec<InstalledApp> = app_paths().iter().filter_map(|p| read_app(p)).collect();
            mark(&mut v);
            v.sort_by_key(|a| a.name.to_lowercase());
            v
        }

        fn measure(&self, app: &InstalledApp) -> Option<u64> {
            Some(measure(Path::new(&app.location)))
        }

        fn winget(&self) -> bool {
            which("brew").is_some()
        }

        fn check_updates(&self, refresh: bool) -> Result<Vec<Update>, String> {
            if refresh && CHECKED.load(Ordering::Relaxed) {
                brew(&["update"], false, 180)?;
            }
            let r = brew(&["info", "--json=v2", "--installed"], false, 120)?;
            let json: serde_json::Value = serde_json::from_str(&r.out).map_err(|_| {
                r.err
                    .lines()
                    .map(str::trim)
                    .rfind(|l| !l.is_empty())
                    .map(String::from)
                    .unwrap_or_else(|| "Couldn't read Homebrew's list".into())
            })?;
            let (updates, b) = parse_brew(&json);
            *brew_state().lock() = b;
            CHECKED.store(true, Ordering::Relaxed);
            Ok(updates)
        }

        fn annotate(&self, apps: &mut [InstalledApp]) {
            mark(apps);
        }

        fn uninstall(&self, app: &InstalledApp) -> Result<(), String> {
            if !app.uninstall.is_empty() {
                return brew_change(&["uninstall", "--cask", &app.uninstall]);
            }
            quit_running(&app.location);
            std::thread::sleep(Duration::from_secs(1));
            match recycle(&app.location) {
                Ok(()) => Ok(()),
                Err(_) if finder_delete(&app.location) => Ok(()),
                Err(e) => Err(e),
            }
        }

        fn upgrade(&self, id: Option<&str>) -> Result<(), String> {
            match id {
                Some(id) if brew_state().lock().cask_tokens.contains(id) => brew_change(&["upgrade", "--cask", id]),
                Some(id) => brew_change(&["upgrade", id]),
                None => brew_change(&["upgrade"]),
            }
        }

        fn open(&self, app: &InstalledApp) -> Result<(), String> {
            open(&[&app.launch])
        }

        fn reveal(&self, path: &str) {
            let _ = open(&["-R", path]);
        }

        fn open_url(&self, url: &str) {
            let _ = open(&[url]);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_brew_info() {
            let json = serde_json::json!({
                "formulae": [
                    {"name": "git", "desc": "Distributed revision control", "outdated": true, "versions": {"stable": "2.48.0"},
                     "installed": [{"version": "2.47.1"}]},
                    {"name": "jq", "outdated": false, "versions": {"stable": "1.7"}, "installed": [{"version": "1.7"}]}
                ],
                "casks": [
                    {"token": "visual-studio-code", "name": ["Microsoft Visual Studio Code"], "desc": "Code editor",
                     "installed": "1.95.0", "version": "1.96.0", "outdated": true,
                     "artifacts": [{"app": ["Visual Studio Code.app"]}, {"zap": []}]}
                ]
            });
            let (updates, b) = parse_brew(&json);
            assert_eq!(updates.len(), 2);
            assert_eq!(updates[0].id, "git");
            assert_eq!(updates[0].installed, "2.47.1");
            assert_eq!(updates[0].available, "2.48.0");
            assert_eq!(updates[1].id, "visual-studio-code");
            assert_eq!(b.casks, vec![("Visual Studio Code".to_string(), "visual-studio-code".to_string())]);
            assert!(b.cask_tokens.contains("visual-studio-code"));
        }

        #[test]
        fn reads_installed_apps() {
            let apps = Mac.scan();
            for a in &apps {
                assert!(a.location.ends_with(".app"));
                assert!(!a.name.is_empty());
            }
        }
    }
}
