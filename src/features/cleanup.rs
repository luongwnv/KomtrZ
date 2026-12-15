use parking_lot::Mutex;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Caches,
    Developer,
    PackageCaches,
    Logs,
    Temporary,
    WindowsUpdate,
    Installers,
    AgentSessions,
    RecycleBin,
}

pub const REAL: bool = cfg!(any(windows, target_os = "macos"));
const MAC: bool = cfg!(target_os = "macos");

impl Kind {
    #[cfg(target_os = "macos")]
    pub const ALL: &[Kind] = &[
        Kind::Caches,
        Kind::Developer,
        Kind::PackageCaches,
        Kind::Logs,
        Kind::Temporary,
        Kind::Installers,
        Kind::AgentSessions,
        Kind::RecycleBin,
    ];
    #[cfg(not(target_os = "macos"))]
    pub const ALL: &[Kind] = &[
        Kind::Caches,
        Kind::Developer,
        Kind::PackageCaches,
        Kind::Logs,
        Kind::Temporary,
        Kind::WindowsUpdate,
        Kind::Installers,
        Kind::AgentSessions,
        Kind::RecycleBin,
    ];

    fn key(self) -> &'static str {
        match self {
            Kind::Caches => "caches",
            Kind::Developer => "developer",
            Kind::PackageCaches => "packageCaches",
            Kind::Logs => "logs",
            Kind::Temporary => "temporary",
            Kind::WindowsUpdate => "windowsUpdate",
            Kind::Installers => "installers",
            Kind::AgentSessions => "agentSessions",
            Kind::RecycleBin => "recycleBin",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Kind::Caches => "Caches",
            Kind::Developer => "Developer",
            Kind::PackageCaches => "Package Caches",
            Kind::Logs => "Logs",
            Kind::Temporary => "Temporary Files",
            Kind::WindowsUpdate => "Windows Update",
            Kind::Installers => "Installers",
            Kind::AgentSessions => "Agent Sessions",
            Kind::RecycleBin => {
                if MAC {
                    "Trash"
                } else {
                    "Recycle Bin"
                }
            }
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Kind::Caches => "Apps make them again as they need them",
            Kind::Developer if MAC => "Xcode's builds, device support and simulator caches",
            Kind::Developer => "Visual Studio, JetBrains and Android Studio caches",
            Kind::PackageCaches => "Downloads package managers fetch again as they install",
            Kind::Logs if MAC => "Apps' logs and crash reports",
            Kind::Logs => "Apps' logs, crash dumps and error reports",
            Kind::Temporary => "Left by apps, unchanged for three days",
            Kind::WindowsUpdate => "Downloaded updates and Delivery Optimization files",
            Kind::Installers if MAC => "Disk images and packages left in Downloads",
            Kind::Installers => "Installers and disk images left in Downloads",
            Kind::AgentSessions => "Claude Code's and Codex's sessions over a month old",
            Kind::RecycleBin => "Deleted for good",
        }
    }

    pub fn icon(self) -> &'static str {
        use egui_phosphor::bold as p;
        match self {
            Kind::Caches => p::ARCHIVE_BOX,
            Kind::Developer => p::HAMMER,
            Kind::PackageCaches => p::PACKAGE,
            Kind::Logs => p::FILE_TEXT,
            Kind::Temporary => p::CLOCK_COUNTER_CLOCKWISE,
            Kind::WindowsUpdate => p::CLOUD_ARROW_DOWN,
            Kind::Installers => p::DISC,
            Kind::AgentSessions => p::SPARKLE,
            Kind::RecycleBin => p::TRASH,
        }
    }

    pub fn safe_by_default(self) -> bool {
        matches!(self, Kind::Caches | Kind::Developer | Kind::PackageCaches | Kind::Logs | Kind::Temporary)
    }

    pub fn note(self) -> Option<&'static str> {
        match self {
            Kind::Developer if MAC => Some("Xcode builds your projects from scratch the next time."),
            Kind::Developer => Some("Visual Studio and JetBrains IDEs index your projects again the next time."),
            Kind::WindowsUpdate => Some("Windows downloads updates again if it still needs them."),
            Kind::RecycleBin if MAC => Some("What is in the Trash is deleted for good."),
            Kind::RecycleBin => Some("What is in the Recycle Bin is deleted for good."),
            Kind::AgentSessions => Some("Claude Code and Codex can no longer resume the sessions removed."),
            _ => None,
        }
    }

    fn blockable(self) -> bool {
        matches!(self, Kind::Caches | Kind::Developer)
    }
}

#[derive(Clone, Debug)]
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub struct Item {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    pub path: String,
    pub targets: Vec<PathBuf>,
    pub contents_only: bool,
    pub older_than: Option<SystemTime>,
    pub size: u64,
    pub files: u64,
    pub blocked_by: Option<String>,
    pub denied: bool,
    pub needs_admin: bool,
    pub owners: Vec<String>,
    pub modified: Option<SystemTime>,
}

impl Item {
    pub fn selectable(&self) -> bool {
        self.blocked_by.is_none() && !self.denied
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Phase {
    Idle,
    Scanning(String),
    Cleaning(String),
    Done,
}

pub struct Model {
    pub items: Vec<Item>,
    pub selected: HashSet<String>,
    pub phase: Phase,
    pub last_scan: Option<SystemTime>,
    pub last_freed: Option<u64>,
    pub needs_admin: bool,
    pub needs_disk_access: bool,
    pub toast: Option<(String, bool)>,
    pub roots: Vec<(String, &'static str)>,
    mock: bool,
}

impl Model {
    pub fn is_busy(&self) -> bool {
        matches!(self.phase, Phase::Scanning(_) | Phase::Cleaning(_))
    }

    pub fn total_found(&self) -> u64 {
        self.items.iter().map(|i| i.size).sum()
    }

    pub fn total_selected(&self) -> u64 {
        self.items.iter().filter(|i| self.selected.contains(&i.id)).map(|i| i.size).sum()
    }

    pub fn is_mock(&self) -> bool {
        self.mock
    }
}

static MODEL: LazyLock<Mutex<Model>> = LazyLock::new(|| {
    Mutex::new(Model {
        items: vec![],
        selected: HashSet::new(),
        phase: Phase::Idle,
        last_scan: None,
        last_freed: None,
        needs_admin: false,
        needs_disk_access: false,
        toast: None,
        roots: vec![],
        mock: !REAL,
    })
});
static CANCEL: AtomicBool = AtomicBool::new(false);

pub fn with<R>(f: impl FnOnce(&mut Model) -> R) -> R {
    f(&mut MODEL.lock())
}

pub fn cancel() {
    CANCEL.store(true, Ordering::Relaxed);
}

fn cancelled() -> bool {
    CANCEL.load(Ordering::Relaxed)
}

#[derive(Default, Clone, Copy)]
pub struct Measured {
    pub bytes: u64,
    pub files: u64,
    pub denied: bool,
}

#[derive(Default, Clone, Copy)]
pub struct Outcome {
    pub freed: u64,
    pub failed: u64,
    pub skipped: u64,
}

impl std::ops::AddAssign for Outcome {
    fn add_assign(&mut self, o: Self) {
        self.freed += o.freed;
        self.failed += o.failed;
        self.skipped += o.skipped;
    }
}

trait Backend: Send + Sync {
    fn candidates(&self) -> Vec<Item>;
    fn measure(&self, item: &Item, cancel: &dyn Fn() -> bool) -> Measured;
    fn remove(&self, item: &Item, cancel: &dyn Fn() -> bool) -> Outcome;
    fn running(&self) -> HashSet<String>;
    fn elevated(&self) -> bool;
    fn roots(&self) -> Vec<(String, &'static str)>;
}

fn backend(mock: bool) -> Box<dyn Backend> {
    #[cfg(windows)]
    if !mock {
        return Box::new(win::Windows);
    }
    #[cfg(target_os = "macos")]
    if !mock {
        return Box::new(mac::Mac);
    }
    let _ = mock;
    Box::new(mock::Mock)
}

fn set_phase(ctx: &egui::Context, p: Phase) {
    MODEL.lock().phase = p;
    ctx.request_repaint();
}

pub fn scan(ctx: &egui::Context, mock: bool) {
    {
        let mut m = MODEL.lock();
        if m.is_busy() {
            return;
        }
        m.mock = mock || !REAL;
        m.phase = Phase::Scanning("Looking through caches, logs and temporary files".into());
    }
    CANCEL.store(false, Ordering::Relaxed);
    let ctx = ctx.clone();
    let mock = MODEL.lock().mock;
    std::thread::Builder::new()
        .name("komtr-cleanup-scan".into())
        .spawn(move || {
            let be = backend(mock);
            let candidates = be.candidates();
            let total = candidates.len();
            let done = AtomicUsize::new(0);
            let measured = parallel_map(candidates, |mut item| {
                let r = be.measure(&item, &cancelled);
                item.size = r.bytes;
                item.files = r.files;
                item.denied = r.denied && r.bytes == 0;
                let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                if d.is_multiple_of(8) {
                    set_phase(&ctx, Phase::Scanning(format!("Measuring {d} of {total} places")));
                }
                item
            });
            let running = be.running();
            let elevated = be.elevated();
            let items: Vec<Item> = measured
                .into_iter()
                .filter(|i| i.size > 0 || (i.denied && (i.kind == Kind::RecycleBin || i.needs_admin)))
                .map(|mut i| {
                    if i.needs_admin && !elevated {
                        i.denied = true;
                    }
                    if i.kind.blockable() && i.owners.iter().any(|o| running.contains(o)) {
                        i.blocked_by = Some(i.name.clone());
                    }
                    i
                })
                .collect();
            let was_cancelled = cancelled();
            let mut m = MODEL.lock();
            m.needs_admin = items.iter().any(|i| i.needs_admin && i.denied);
            m.needs_disk_access = MAC && !mock && items.iter().any(|i| i.kind == Kind::RecycleBin && i.denied);
            m.selected = items.iter().filter(|i| i.kind.safe_by_default() && i.selectable()).map(|i| i.id.clone()).collect();
            m.items = items;
            m.roots = be.roots();
            m.phase = if was_cancelled { Phase::Idle } else { Phase::Done };
            m.last_scan = Some(SystemTime::now());
            if was_cancelled {
                m.toast = Some(("Scan cancelled".into(), false));
            }
            drop(m);
            ctx.request_repaint();
        })
        .ok();
}

pub fn clean(ctx: &egui::Context) {
    let (targets, mock) = {
        let mut m = MODEL.lock();
        if m.is_busy() {
            return;
        }
        let t: Vec<Item> = m.items.iter().filter(|i| m.selected.contains(&i.id) && i.selectable()).cloned().collect();
        if t.is_empty() {
            return;
        }
        m.phase = Phase::Cleaning("Cleaning".into());
        (t, m.mock)
    };
    CANCEL.store(false, Ordering::Relaxed);
    let ctx = ctx.clone();
    std::thread::Builder::new()
        .name("komtr-cleanup-clean".into())
        .spawn(move || {
            let be = backend(mock);
            let mut out = Outcome::default();
            for (i, item) in targets.iter().enumerate() {
                if cancelled() {
                    break;
                }
                set_phase(&ctx, Phase::Cleaning(format!("Cleaning {} ({} of {})", item.name, i + 1, targets.len())));
                out += be.remove(item, &cancelled);
            }
            let freed = crate::fmt::bytes(out.freed as f64);
            {
                let mut m = MODEL.lock();
                m.last_freed = Some(out.freed);
                m.toast = Some(if out.failed > 0 {
                    (format!("Freed {freed}; {} files couldn't be removed", out.failed), true)
                } else if out.skipped > 0 {
                    (format!("Freed {freed}; skipped {} files in use", out.skipped), false)
                } else {
                    (format!("Freed {freed}"), false)
                });
                m.phase = Phase::Idle;
            }
            scan(&ctx, mock);
        })
        .ok();
}

pub fn take_toast() -> Option<(String, bool)> {
    MODEL.lock().toast.take()
}

pub fn display_path(path: &str, roots: &[(String, &'static str)]) -> String {
    for (root, alias) in roots {
        if !root.is_empty()
            && let (Some(head), Some(rest)) = (path.get(..root.len()), path.get(root.len()..))
            && head.eq_ignore_ascii_case(root)
        {
            return format!("{alias}{rest}");
        }
    }
    path.to_string()
}

pub fn reveal(item: &Item) {
    if MODEL.lock().mock {
        return;
    }
    #[cfg(windows)]
    {
        let mut cmd = std::process::Command::new("explorer.exe");
        if item.kind == Kind::RecycleBin {
            cmd.arg("shell:RecycleBinFolder");
        } else {
            cmd.arg(format!("/select,{}", item.path));
        }
        let _ = cmd.spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = std::process::Command::new("/usr/bin/open");
        if item.kind != Kind::RecycleBin {
            cmd.arg("-R");
        }
        let _ = cmd.arg(&item.path).spawn();
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = item;
}

pub fn restart_elevated() -> bool {
    if MODEL.lock().mock {
        return false;
    }
    #[cfg(windows)]
    {
        if win::relaunch_as_admin() {
            std::process::exit(0);
        }
    }
    false
}

fn parallel_map<F>(items: Vec<Item>, f: F) -> Vec<Item>
where
    F: Fn(Item) -> Item + Sync,
{
    let n = items.len();
    let slots: Vec<Mutex<Option<Item>>> = items.into_iter().map(|i| Mutex::new(Some(i))).collect();
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);
    std::thread::scope(|s| {
        for _ in 0..workers.min(n.max(1)) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    let taken = slots[i].lock().take();
                    if let Some(item) = taken {
                        let r = f(item);
                        *slots[i].lock() = Some(r);
                    }
                }
            });
        }
    });
    slots.into_iter().filter_map(|s| s.into_inner()).collect()
}

fn item(kind: Kind, name: &str, targets: Vec<PathBuf>, contents_only: bool, older_than: Option<SystemTime>) -> Item {
    let path = targets.first().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    Item {
        id: format!("{}:{}", kind.key(), path),
        kind,
        name: name.to_string(),
        path,
        targets,
        contents_only,
        older_than,
        size: 0,
        files: 0,
        blocked_by: None,
        denied: false,
        needs_admin: false,
        owners: vec![],
        modified: None,
    }
}

fn days_ago(d: u64) -> SystemTime {
    SystemTime::now() - Duration::from_secs(d * 86_400)
}

#[cfg(any(windows, target_os = "macos", test))]
mod fs {
    use super::{Measured, Outcome};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::SystemTime;

    pub fn exists(p: &Path) -> bool {
        fs::symlink_metadata(p).is_ok()
    }

    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub fn is_dir(p: &Path) -> bool {
        fs::symlink_metadata(p).map(|m| m.is_dir()).unwrap_or(false)
    }

    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub fn modified(p: &Path) -> Option<SystemTime> {
        fs::symlink_metadata(p).and_then(|m| m.modified()).ok()
    }

    pub fn children(p: &Path) -> Vec<PathBuf> {
        fs::read_dir(p).map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).collect()).unwrap_or_default()
    }

    fn denied(e: &std::io::Error) -> bool {
        e.kind() == std::io::ErrorKind::PermissionDenied
    }

    pub fn walk(root: &Path, cancel: &dyn Fn() -> bool, mut visit: impl FnMut(&Path, &fs::Metadata)) -> bool {
        let mut denied_any = false;
        let mut stack = vec![root.to_path_buf()];
        let mut count = 0u32;
        while let Some(p) = stack.pop() {
            count = count.wrapping_add(1);
            if count & 0x3FF == 0 && cancel() {
                break;
            }
            let meta = match fs::symlink_metadata(&p) {
                Ok(m) => m,
                Err(e) => {
                    denied_any |= denied(&e);
                    continue;
                }
            };
            if meta.is_symlink() {
                continue;
            }
            if meta.is_dir() {
                match fs::read_dir(&p) {
                    Ok(rd) => stack.extend(rd.filter_map(|e| e.ok().map(|e| e.path()))),
                    Err(e) => denied_any |= denied(&e),
                }
            } else {
                visit(&p, &meta);
            }
        }
        denied_any
    }

    pub fn measure(path: &Path, older_than: Option<SystemTime>, cancel: &dyn Fn() -> bool) -> Measured {
        let mut r = Measured::default();
        if !exists(path) {
            return r;
        }
        r.denied = walk(path, cancel, |_, m| {
            if let Some(cut) = older_than
                && m.modified().map(|t| t > cut).unwrap_or(true)
            {
                return;
            }
            r.bytes += m.len();
            r.files += 1;
        });
        r
    }

    fn in_use(e: &std::io::Error) -> bool {
        cfg!(windows) && matches!(e.raw_os_error(), Some(32) | Some(33))
    }

    fn remove_file(p: &Path, size: u64, out: &mut Outcome) {
        let mut res = fs::remove_file(p);
        if let Err(e) = &res
            && denied(e)
            && let Ok(m) = fs::metadata(p)
            && m.permissions().readonly()
        {
            let mut perm = m.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perm.set_readonly(false);
            if fs::set_permissions(p, perm).is_ok() {
                res = fs::remove_file(p);
            }
        }
        match res {
            Ok(()) => out.freed += size,
            Err(e) if in_use(&e) => out.skipped += 1,
            Err(_) => out.failed += 1,
        }
    }

    pub fn remove_tree(p: &Path, cancel: &dyn Fn() -> bool, out: &mut Outcome) {
        let Ok(meta) = fs::symlink_metadata(p) else { return };
        if meta.is_symlink() {
            if fs::remove_file(p).or_else(|_| fs::remove_dir(p)).is_err() {
                out.failed += 1;
            }
            return;
        }
        if !meta.is_dir() {
            remove_file(p, meta.len(), out);
            return;
        }
        for c in children(p) {
            if cancel() {
                return;
            }
            remove_tree(&c, cancel, out);
        }
        let _ = fs::remove_dir(p);
    }

    pub fn remove_older(root: &Path, cut: SystemTime, cancel: &dyn Fn() -> bool, out: &mut Outcome) {
        let mut victims = vec![];
        walk(root, cancel, |p, m| {
            if m.modified().map(|t| t < cut).unwrap_or(false) {
                victims.push((p.to_path_buf(), m.len()));
            }
        });
        for (p, size) in victims {
            if cancel() {
                return;
            }
            remove_file(&p, size, out);
        }
    }

    pub fn remove(target: &Path, contents_only: bool, older_than: Option<SystemTime>, cancel: &dyn Fn() -> bool) -> Outcome {
        let mut out = Outcome::default();
        if let Some(cut) = older_than {
            remove_older(target, cut, cancel, &mut out);
        } else if contents_only {
            for c in children(target) {
                if cancel() {
                    break;
                }
                remove_tree(&c, cancel, &mut out);
            }
        } else {
            remove_tree(target, cancel, &mut out);
        }
        out
    }
}

#[cfg(windows)]
mod win {
    use super::{Backend, Item, Kind, Measured, Outcome, days_ago, fs, item};
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};

    pub struct Windows;

    const RECYCLE_BIN: &str = "shell:RecycleBinFolder";

    fn env_path(var: &str, fallback: &str) -> PathBuf {
        std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(fallback))
    }

    struct Dirs {
        home: PathBuf,
        local: PathBuf,
        roaming: PathBuf,
        windows: PathBuf,
        program_data: PathBuf,
    }

    fn dirs() -> Dirs {
        let home = dirs::home_dir().unwrap_or_else(|| env_path("USERPROFILE", r"C:\Users\Default"));
        Dirs {
            local: dirs::cache_dir().unwrap_or_else(|| home.join(r"AppData\Local")),
            roaming: dirs::data_dir().unwrap_or_else(|| home.join(r"AppData\Roaming")),
            windows: env_path("SystemRoot", r"C:\Windows"),
            program_data: env_path("ProgramData", r"C:\ProgramData"),
            home,
        }
    }

    const CHROMIUM_CACHES: [&str; 8] = [
        "Cache",
        "Code Cache",
        "GPUCache",
        "DawnCache",
        "DawnGraphiteCache",
        "DawnWebGPUCache",
        r"Service Worker\CacheStorage",
        r"Service Worker\ScriptCache",
    ];

    fn chromium(user_data: &Path) -> Vec<PathBuf> {
        let mut out = vec![];
        for profile in fs::children(user_data) {
            let name = profile.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if name == "Default" || name.starts_with("Profile ") || name == "Guest Profile" {
                out.extend(CHROMIUM_CACHES.iter().map(|c| profile.join(c)));
            }
        }
        out.extend(["ShaderCache", "GrShaderCache", "GraphiteDawnCache"].iter().map(|c| user_data.join(c)));
        out
    }

    fn electron(dir: &Path) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = CHROMIUM_CACHES.iter().map(|c| dir.join(c)).collect();
        v.push(dir.join("CachedData"));
        v
    }

    fn folder_name(p: &Path) -> String {
        p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    fn owner_key(name: &str) -> String {
        name.to_lowercase().replace([' ', '-', '_'], "")
    }

    struct Builder {
        out: Vec<Item>,
        claimed: Vec<PathBuf>,
    }

    impl Builder {
        fn add(
            &mut self,
            kind: Kind,
            name: &str,
            paths: Vec<PathBuf>,
            contents_only: bool,
            older_than: Option<std::time::SystemTime>,
        ) -> Option<&mut Item> {
            self.claimed.extend(paths.iter().cloned());
            let existing: Vec<PathBuf> = paths.into_iter().filter(|p| fs::exists(p)).collect();
            if existing.is_empty() {
                return None;
            }
            let mut it = item(kind, name, existing, contents_only, older_than);
            it.modified = fs::modified(&it.targets[0]);
            self.out.push(it);
            self.out.last_mut()
        }

        fn add_owned(&mut self, kind: Kind, name: &str, paths: Vec<PathBuf>, owners: &[&str]) {
            if let Some(it) = self.add(kind, name, paths, true, None) {
                it.owners = owners.iter().map(|o| o.to_string()).collect();
            }
        }

        fn add_admin(&mut self, kind: Kind, name: &str, paths: Vec<PathBuf>, older_than: Option<std::time::SystemTime>) {
            if let Some(it) = self.add(kind, name, paths, true, older_than) {
                it.needs_admin = true;
            }
        }

        fn is_claimed(&self, p: &Path) -> bool {
            self.claimed.iter().any(|c| c.starts_with(p) || p.starts_with(c))
        }
    }

    fn named_subfolders(roots: &[&Path], names: &[&str], skip: &[&str]) -> Vec<(String, PathBuf)> {
        let mut out = vec![];
        for root in roots {
            for a in fs::children(root) {
                if !fs::is_dir(&a) {
                    continue;
                }
                let an = folder_name(&a);
                if skip.iter().any(|s| s.eq_ignore_ascii_case(&an)) {
                    continue;
                }
                for n in names {
                    let p = a.join(n);
                    if fs::is_dir(&p) {
                        out.push((an.clone(), p));
                    }
                }
                for b in fs::children(&a) {
                    if !fs::is_dir(&b) {
                        continue;
                    }
                    for n in names {
                        let p = b.join(n);
                        if fs::is_dir(&p) {
                            out.push((folder_name(&b), p));
                        }
                    }
                }
            }
        }
        out
    }

    const SKIP_GENERIC: [&str; 10] =
        ["Packages", "Microsoft", "Temp", "Google", "Mozilla", "BraveSoftware", "JetBrains", "Komtr", "KomtrZ", "Programs"];

    impl Backend for Windows {
        fn candidates(&self) -> Vec<Item> {
            let d = dirs();
            let (h, l, r) = (&d.home, &d.local, &d.roaming);
            let mut b = Builder { out: vec![], claimed: vec![] };

            let packages: Vec<(&str, Vec<PathBuf>)> = vec![
                ("npm", vec![l.join(r"npm-cache\_cacache"), r.join(r"npm-cache\_cacache")]),
                ("pnpm", vec![l.join(r"pnpm\store"), l.join("pnpm-cache")]),
                ("Yarn", vec![l.join(r"Yarn\Cache"), l.join(r"Yarn\Berry\cache")]),
                ("Bun", vec![h.join(r".bun\install\cache")]),
                ("pip", vec![l.join(r"pip\Cache"), l.join(r"pip\cache")]),
                ("uv", vec![l.join(r"uv\cache")]),
                ("Cargo", vec![h.join(r".cargo\registry\cache"), h.join(r".cargo\git\db")]),
                ("Go build", vec![l.join("go-build")]),
                ("Gradle", vec![h.join(r".gradle\caches")]),
                ("NuGet", vec![l.join(r"NuGet\v3-cache"), l.join(r"NuGet\Cache"), l.join(r"NuGet\plugins-cache")]),
                ("Deno", vec![l.join("deno")]),
                ("Playwright", vec![l.join("ms-playwright")]),
                ("node-gyp", vec![l.join(r"node-gyp\Cache")]),
                ("TypeScript", vec![l.join(r"Microsoft\TypeScript")]),
                ("Scoop", vec![h.join(r"scoop\cache")]),
                ("Chocolatey", vec![l.join(r"Temp\chocolatey")]),
            ];
            for (name, paths) in packages {
                b.add(Kind::PackageCaches, name, paths, true, None);
            }

            let mut vs = vec![];
            for v in fs::children(&l.join(r"Microsoft\VisualStudio")) {
                vs.push(v.join("ComponentModelCache"));
                vs.push(v.join(r"Designer\ShadowCache"));
            }
            b.add_owned(Kind::Developer, "Visual Studio caches", vs, &["devenv"]);
            for ide in fs::children(&l.join("JetBrains")) {
                if fs::is_dir(&ide.join("caches")) {
                    let name = folder_name(&ide);
                    b.add_owned(Kind::Developer, &format!("JetBrains {name}"), vec![ide.join("caches")], &JETBRAINS);
                }
            }
            for st in fs::children(&l.join("Google")) {
                let name = folder_name(&st);
                if let Some(ver) = name.strip_prefix("AndroidStudio") {
                    b.add_owned(Kind::Developer, &format!("Android Studio {ver}"), vec![st.join("caches")], &["studio64"]);
                }
            }
            b.add_owned(Kind::Developer, "Unity cache", vec![l.join(r"Unity\cache")], &["unity"]);

            let browsers: [(&str, PathBuf, &[&str]); 4] = [
                ("Google Chrome", l.join(r"Google\Chrome\User Data"), &["chrome"]),
                ("Microsoft Edge", l.join(r"Microsoft\Edge\User Data"), &["msedge"]),
                ("Brave", l.join(r"BraveSoftware\Brave-Browser\User Data"), &["brave"]),
                ("Vivaldi", l.join(r"Vivaldi\User Data"), &["vivaldi"]),
            ];
            for (name, ud, owners) in browsers {
                b.add_owned(Kind::Caches, name, chromium(&ud), owners);
            }
            let mut ff = vec![];
            for p in fs::children(&l.join(r"Mozilla\Firefox\Profiles")) {
                ff.push(p.join("cache2"));
                ff.push(p.join("startupCache"));
            }
            b.add_owned(Kind::Caches, "Firefox", ff, &["firefox"]);
            let apps: [(&str, PathBuf, &[&str]); 9] = [
                ("Visual Studio Code", r.join("Code"), &["code"]),
                ("Cursor", r.join("Cursor"), &["cursor"]),
                ("Slack", r.join("Slack"), &["slack"]),
                ("Discord", r.join("discord"), &["discord"]),
                ("Microsoft Teams (classic)", r.join(r"Microsoft\Teams"), &["teams"]),
                ("Notion", r.join("Notion"), &["notion"]),
                ("Obsidian", r.join("obsidian"), &["obsidian"]),
                ("Postman", r.join("Postman"), &["postman"]),
                ("Figma", r.join("Figma"), &["figma"]),
            ];
            for (name, dir, owners) in apps {
                b.add_owned(Kind::Caches, name, electron(&dir), owners);
            }
            b.add_owned(
                Kind::Caches,
                "Microsoft Teams",
                electron(&l.join(r"Packages\MSTeams_8wekyb3d8bbwe\LocalCache\Microsoft\MSTeams\EBWebView\Default")),
                &["ms-teams", "msteams"],
            );
            b.add_owned(Kind::Caches, "Spotify", vec![l.join(r"Spotify\Data"), l.join(r"Spotify\Browser\Cache")], &["spotify"]);
            b.add_owned(Kind::Caches, "Internet cache", vec![l.join(r"Microsoft\Windows\INetCache")], &[]);
            b.add_owned(Kind::Caches, "DirectX shader cache", vec![l.join("D3DSCache")], &[]);
            b.add_owned(
                Kind::Caches,
                "NVIDIA shader cache",
                vec![l.join(r"NVIDIA\DXCache"), l.join(r"NVIDIA\GLCache"), l.join(r"NVIDIA Corporation\NV_Cache")],
                &[],
            );
            b.add_owned(
                Kind::Caches,
                "AMD shader cache",
                vec![l.join(r"AMD\DxCache"), l.join(r"AMD\DxcCache"), l.join(r"AMD\GLCache"), l.join(r"AMD\VkCache")],
                &[],
            );
            b.add_owned(Kind::Caches, "Intel shader cache", vec![l.join(r"Intel\ShaderCache")], &[]);
            let explorer = l.join(r"Microsoft\Windows\Explorer");
            let thumbs: Vec<PathBuf> = fs::children(&explorer)
                .into_iter()
                .filter(|p| {
                    let n = folder_name(p).to_lowercase();
                    (n.starts_with("thumbcache_") || n.starts_with("iconcache_")) && n.ends_with(".db")
                })
                .collect();
            if let Some(it) = b.add(Kind::Caches, "Thumbnail cache", thumbs, false, None) {
                it.path = explorer.to_string_lossy().into_owned();
                it.id = format!("caches:{}", it.path);
            }
            for (name, p) in named_subfolders(&[l, r], &["Cache", "Caches"], &SKIP_GENERIC) {
                if !b.is_claimed(&p) {
                    let key = owner_key(&name);
                    b.add_owned(Kind::Caches, &name, vec![p], &[&key]);
                }
            }

            b.add(Kind::Logs, "Crash dumps", vec![l.join("CrashDumps")], true, None);
            b.add(
                Kind::Logs,
                "Windows Error Reporting",
                vec![l.join(r"Microsoft\Windows\WER\ReportArchive"), l.join(r"Microsoft\Windows\WER\ReportQueue")],
                true,
                None,
            );
            let sys_wer = d.program_data.join(r"Microsoft\Windows\WER");
            b.add_admin(Kind::Logs, "System error reports", vec![sys_wer.join("ReportArchive"), sys_wer.join("ReportQueue")], None);
            for (name, p) in named_subfolders(&[l, r], &["logs", "Logs"], &["Packages", "Microsoft", "Temp", "Komtr", "KomtrZ"]) {
                if !b.is_claimed(&p) {
                    b.add(Kind::Logs, &name, vec![p], true, None);
                }
            }

            b.add(Kind::Temporary, "Temporary files", vec![std::env::temp_dir()], true, Some(days_ago(3)));
            b.add_admin(Kind::Temporary, "Windows temporary files", vec![d.windows.join("Temp")], Some(days_ago(3)));

            b.add_admin(Kind::WindowsUpdate, "Update downloads", vec![d.windows.join(r"SoftwareDistribution\Download")], None);
            b.add_admin(
                Kind::WindowsUpdate,
                "Delivery Optimization",
                vec![d.windows.join(r"ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache")],
                None,
            );

            if let Some(dl) = dirs::download_dir() {
                for p in fs::children(&dl) {
                    let n = folder_name(&p);
                    let lower = n.to_lowercase();
                    let ext = Path::new(&lower).extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                    let installer = matches!(ext.as_str(), "msi" | "msix" | "msixbundle" | "appx" | "appxbundle" | "iso" | "img")
                        || (ext == "exe" && ["setup", "install", "installer"].iter().any(|k| lower.contains(k)));
                    if installer && !fs::is_dir(&p) {
                        b.add(Kind::Installers, &n, vec![p], false, None);
                    }
                }
            }

            for p in fs::children(&h.join(r".claude\projects")) {
                if fs::is_dir(&p) {
                    let name = folder_name(&p).replace('-', "/");
                    let last = name.rsplit('/').find(|s| !s.is_empty()).unwrap_or(&name).to_string();
                    b.add(Kind::AgentSessions, &format!("Claude Code: {last}"), vec![p], true, Some(days_ago(30)));
                }
            }
            b.add(Kind::AgentSessions, "Codex sessions", vec![h.join(r".codex\sessions")], true, Some(days_ago(30)));
            b.add(Kind::AgentSessions, "Codex archived sessions", vec![h.join(r".codex\archived_sessions")], true, Some(days_ago(30)));

            let mut bin = item(Kind::RecycleBin, "Recycle Bin", vec![PathBuf::from(RECYCLE_BIN)], true, None);
            bin.path = "Recycle Bin".into();
            b.out.push(bin);
            b.out
        }

        fn measure(&self, item: &Item, cancel: &dyn Fn() -> bool) -> Measured {
            if item.kind == Kind::RecycleBin {
                return recycle_bin_size();
            }
            let mut total = Measured::default();
            for t in &item.targets {
                let r = fs::measure(t, item.older_than, cancel);
                total.bytes += r.bytes;
                total.files += r.files;
                total.denied |= r.denied;
            }
            total
        }

        fn remove(&self, item: &Item, cancel: &dyn Fn() -> bool) -> Outcome {
            if item.kind == Kind::RecycleBin {
                return empty_recycle_bin(item.size);
            }
            let mut out = Outcome::default();
            for t in &item.targets {
                out += fs::remove(t, item.contents_only, item.older_than, cancel);
            }
            out
        }

        fn running(&self) -> HashSet<String> {
            use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
            let Ok(mut s) = System::new() else { return HashSet::new() };
            s.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
            s.processes()
                .values()
                .map(|p| {
                    let n = p.name().to_string_lossy().to_lowercase();
                    owner_key(n.strip_suffix(".exe").unwrap_or(&n))
                })
                .collect()
        }

        fn elevated(&self) -> bool {
            unsafe { windows::Win32::UI::Shell::IsUserAnAdmin().as_bool() }
        }

        fn roots(&self) -> Vec<(String, &'static str)> {
            let d = dirs();
            vec![
                (d.local.to_string_lossy().into_owned(), "%LOCALAPPDATA%"),
                (d.roaming.to_string_lossy().into_owned(), "%APPDATA%"),
                (d.home.to_string_lossy().into_owned(), "~"),
            ]
        }
    }

    const JETBRAINS: [&str; 11] = [
        "idea64",
        "pycharm64",
        "rider64",
        "webstorm64",
        "clion64",
        "goland64",
        "rustrover64",
        "datagrip64",
        "phpstorm64",
        "rubymine64",
        "fleet",
    ];

    fn recycle_bin_size() -> Measured {
        use windows::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};
        let mut info = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
        match unsafe { SHQueryRecycleBinW(windows::core::PCWSTR::null(), &mut info) } {
            Ok(()) => Measured { bytes: info.i64Size.max(0) as u64, files: info.i64NumItems.max(0) as u64, denied: false },
            Err(_) => Measured { denied: true, ..Default::default() },
        }
    }

    fn empty_recycle_bin(size: u64) -> Outcome {
        use windows::Win32::UI::Shell::{SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW};
        let before = recycle_bin_size().bytes.max(size);
        let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
        let ok = unsafe { SHEmptyRecycleBinW(None, windows::core::PCWSTR::null(), flags) }.is_ok();
        let after = recycle_bin_size().bytes;
        Outcome { freed: before.saturating_sub(after), failed: if ok { 0 } else { 1 }, skipped: 0 }
    }

    pub fn relaunch_as_admin() -> bool {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::{HSTRING, PCWSTR, w};
        let Ok(exe) = std::env::current_exe() else { return false };
        let file = HSTRING::from(exe.as_os_str());
        let h = unsafe { ShellExecuteW(None, w!("runas"), &file, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
        h.0 as isize > 32
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{Backend, Item, Kind, Measured, Outcome, days_ago, fs, item};
    use std::collections::{HashMap, HashSet};
    use std::path::{Path, PathBuf};
    use std::time::SystemTime;

    pub struct Mac;

    fn home() -> PathBuf {
        dirs::home_dir().unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()))
    }

    fn file_name(p: &Path) -> String {
        p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    fn bundle_id(app: &Path) -> Option<String> {
        let d = crate::data::macos::info_plist(&app.to_string_lossy())?;
        d.get("CFBundleIdentifier").and_then(|v| v.as_string()).map(str::to_string).filter(|s| !s.is_empty())
    }

    fn is_app(p: &Path) -> bool {
        p.extension().is_some_and(|e| e.eq_ignore_ascii_case("app"))
    }

    fn installed_apps(home: &Path) -> HashMap<String, String> {
        let mut apps = vec![];
        let roots = [
            PathBuf::from("/Applications"),
            PathBuf::from("/System/Applications"),
            PathBuf::from("/System/Applications/Utilities"),
            PathBuf::from("/System/Library/CoreServices"),
            home.join("Applications"),
        ];
        for root in &roots {
            for p in fs::children(root) {
                if is_app(&p) {
                    apps.push(p);
                } else if fs::is_dir(&p) {
                    apps.extend(fs::children(&p).into_iter().filter(|c| is_app(c)));
                }
            }
        }
        let mut out = HashMap::new();
        for app in apps {
            if let Some(id) = bundle_id(&app) {
                let name = app.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                out.entry(id.to_lowercase()).or_insert(name);
            }
        }
        out
    }

    fn pretty_name(folder: &str, apps: &HashMap<String, String>) -> String {
        if folder.contains('.')
            && let Some(name) = apps.get(&folder.to_lowercase())
        {
            return name.clone();
        }
        folder.strip_prefix("com.apple.").map(str::to_string).unwrap_or_else(|| folder.to_string())
    }

    struct Builder {
        out: Vec<Item>,
    }

    impl Builder {
        fn add(
            &mut self,
            kind: Kind,
            name: &str,
            paths: Vec<PathBuf>,
            contents_only: bool,
            older_than: Option<SystemTime>,
        ) -> Option<&mut Item> {
            let existing: Vec<PathBuf> = paths.into_iter().filter(|p| fs::exists(p)).collect();
            if existing.is_empty() {
                return None;
            }
            let mut it = item(kind, name, existing, contents_only, older_than);
            it.modified = fs::modified(&it.targets[0]);
            self.out.push(it);
            self.out.last_mut()
        }
    }

    impl Backend for Mac {
        fn candidates(&self) -> Vec<Item> {
            let h = home();
            let lib = h.join("Library");
            let caches = lib.join("Caches");
            let apps = installed_apps(&h);
            let mut b = Builder { out: vec![] };

            let packages: Vec<(&str, Vec<PathBuf>)> = vec![
                ("npm", vec![h.join(".npm/_cacache")]),
                ("pnpm", vec![lib.join("pnpm/store"), caches.join("pnpm")]),
                ("Yarn", vec![caches.join("Yarn")]),
                ("Bun", vec![h.join(".bun/install/cache"), caches.join("bun")]),
                ("pip", vec![caches.join("pip")]),
                ("uv", vec![h.join(".cache/uv")]),
                ("Homebrew", vec![caches.join("Homebrew")]),
                ("Cargo", vec![h.join(".cargo/registry/cache"), h.join(".cargo/git/db")]),
                ("Go build", vec![caches.join("go-build")]),
                ("Gradle", vec![h.join(".gradle/caches")]),
                ("CocoaPods", vec![caches.join("CocoaPods")]),
                ("Swift Package Manager", vec![caches.join("org.swift.swiftpm")]),
                ("Deno", vec![caches.join("deno")]),
                ("Playwright", vec![caches.join("ms-playwright")]),
                ("node-gyp", vec![caches.join("node-gyp")]),
                ("TypeScript", vec![caches.join("typescript")]),
            ];
            let mut claimed: HashSet<PathBuf> = HashSet::new();
            for (name, paths) in packages {
                claimed.extend(paths.iter().cloned());
                b.add(Kind::PackageCaches, name, paths, true, None);
            }

            for p in fs::children(&caches) {
                if claimed.contains(&p) || !fs::is_dir(&p) {
                    continue;
                }
                let folder = file_name(&p);
                if let Some(it) = b.add(Kind::Caches, &pretty_name(&folder, &apps), vec![p], true, None) {
                    it.owners = vec![folder.to_lowercase()];
                }
            }

            let xcode = lib.join("Developer/Xcode");
            b.add(Kind::Developer, "Xcode DerivedData", vec![xcode.join("DerivedData")], true, None);
            b.add(
                Kind::Developer,
                "Xcode Device Support",
                vec![xcode.join("iOS DeviceSupport"), xcode.join("watchOS DeviceSupport"), xcode.join("tvOS DeviceSupport")],
                true,
                None,
            );
            b.add(Kind::Developer, "Xcode Previews", vec![xcode.join("UserData/Previews")], true, None);
            b.add(Kind::Developer, "Simulator Caches", vec![lib.join("Developer/CoreSimulator/Caches")], true, None);
            b.add(Kind::Developer, "Xcode Archives Products", vec![xcode.join("Products")], true, None);

            for p in fs::children(&lib.join("Logs")) {
                let dir = fs::is_dir(&p);
                b.add(Kind::Logs, &pretty_name(&file_name(&p), &apps), vec![p], dir, None);
            }

            b.add(Kind::Temporary, "Temporary files", vec![std::env::temp_dir()], true, Some(days_ago(3)));

            for p in fs::children(&h.join("Downloads")) {
                let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                if matches!(ext.as_str(), "dmg" | "pkg" | "mpkg" | "iso" | "xip") {
                    let name = file_name(&p);
                    b.add(Kind::Installers, &name, vec![p], false, None);
                }
            }

            for p in fs::children(&h.join(".claude/projects")) {
                if fs::is_dir(&p) {
                    let name = file_name(&p).replace('-', "/");
                    let last = name.rsplit('/').find(|s| !s.is_empty()).unwrap_or(&name).to_string();
                    b.add(Kind::AgentSessions, &format!("Claude Code: {last}"), vec![p], true, Some(days_ago(30)));
                }
            }
            b.add(Kind::AgentSessions, "Codex sessions", vec![h.join(".codex/sessions")], true, Some(days_ago(30)));
            b.add(Kind::AgentSessions, "Codex archived sessions", vec![h.join(".codex/archived_sessions")], true, Some(days_ago(30)));

            b.add(Kind::RecycleBin, "Trash", vec![h.join(".Trash")], true, None);
            b.out
        }

        fn measure(&self, item: &Item, cancel: &dyn Fn() -> bool) -> Measured {
            let mut total = Measured::default();
            for t in &item.targets {
                let r = fs::measure(t, item.older_than, cancel);
                total.bytes += r.bytes;
                total.files += r.files;
                total.denied |= r.denied;
            }
            total
        }

        fn remove(&self, item: &Item, cancel: &dyn Fn() -> bool) -> Outcome {
            let mut out = Outcome::default();
            for t in &item.targets {
                out += fs::remove(t, item.contents_only, item.older_than, cancel);
            }
            out
        }

        fn running(&self) -> HashSet<String> {
            use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
            let Ok(mut s) = System::new() else { return HashSet::new() };
            s.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet));
            let bundles: HashSet<PathBuf> = s
                .processes()
                .values()
                .filter_map(|p| {
                    let exe = p.exe()?.to_string_lossy().into_owned();
                    let i = exe.rfind(".app/")?;
                    Some(PathBuf::from(&exe[..i + 4]))
                })
                .collect();
            bundles.iter().filter_map(|b| bundle_id(b)).map(|id| id.to_lowercase()).collect()
        }

        fn elevated(&self) -> bool {
            true
        }

        fn roots(&self) -> Vec<(String, &'static str)> {
            vec![(home().to_string_lossy().into_owned(), "~")]
        }
    }
}

mod mock {
    use super::{Backend, Item, Kind, Measured, Outcome, days_ago, item};
    use parking_lot::Mutex;
    use std::collections::HashSet;
    use std::path::PathBuf;
    use std::time::Duration;

    pub struct Mock;

    static REMOVED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    const HOME: &str = r"C:\Users\komtr";
    const LOCAL: &str = r"C:\Users\komtr\AppData\Local";
    const ROAMING: &str = r"C:\Users\komtr\AppData\Roaming";
    const MB: f64 = 1024.0 * 1024.0;

    type Row = (Kind, &'static str, &'static str, f64, u64, u64, &'static str, bool);

    #[rustfmt::skip]
    const DATA: &[Row] = &[
        (Kind::Caches, "Google Chrome", r"%L\Google\Chrome\User Data\Default\Cache", 2480.0, 18_400, 0, "chrome", false),
        (Kind::Caches, "Microsoft Edge", r"%L\Microsoft\Edge\User Data\Default\Cache", 1630.0, 12_100, 0, "msedge", false),
        (Kind::Caches, "Spotify", r"%L\Spotify\Data", 1240.0, 3_820, 1, "spotify", false),
        (Kind::Caches, "Firefox", r"%L\Mozilla\Firefox\Profiles\k2x9q1.default-release\cache2", 912.0, 9_310, 2, "firefox", false),
        (Kind::Caches, "Microsoft Teams", r"%L\Packages\MSTeams_8wekyb3d8bbwe\LocalCache\Microsoft\MSTeams\EBWebView\Default\Cache", 784.0, 5_200, 0, "msteams", false),
        (Kind::Caches, "DirectX shader cache", r"%L\D3DSCache", 548.0, 1_420, 4, "", false),
        (Kind::Caches, "Discord", r"%R\discord\Cache", 412.0, 2_960, 1, "discord", false),
        (Kind::Caches, "NVIDIA shader cache", r"%L\NVIDIA\DXCache", 386.0, 880, 6, "", false),
        (Kind::Caches, "Slack", r"%R\Slack\Cache", 318.0, 2_110, 3, "slack", false),
        (Kind::Caches, "Visual Studio Code", r"%R\Code\Cache", 264.0, 1_870, 0, "code", false),
        (Kind::Caches, "Internet cache", r"%L\Microsoft\Windows\INetCache", 182.0, 4_010, 5, "", false),
        (Kind::Caches, "Thumbnail cache", r"%L\Microsoft\Windows\Explorer", 96.4, 14, 1, "", false),
        (Kind::Caches, "Steam", r"%L\Steam\htmlcache\Cache", 88.2, 640, 9, "steam", false),
        (Kind::Caches, "Zoom", r"%R\Zoom\data\Cache", 31.5, 210, 14, "zoom", false),
        (Kind::Developer, "JetBrains Rider2025.2", r"%L\JetBrains\Rider2025.2\caches", 2940.0, 41_000, 1, "rider64", false),
        (Kind::Developer, "Android Studio 2025.1", r"%L\Google\AndroidStudio2025.1\caches", 1120.0, 18_600, 8, "studio64", false),
        (Kind::Developer, "Visual Studio caches", r"%L\Microsoft\VisualStudio\17.0_4b1d2a3f\ComponentModelCache", 812.0, 9_400, 2, "devenv", false),
        (Kind::PackageCaches, "pnpm", r"%L\pnpm\store", 6830.0, 412_000, 1, "", false),
        (Kind::PackageCaches, "npm", r"%L\npm-cache\_cacache", 3240.0, 188_000, 0, "", false),
        (Kind::PackageCaches, "uv", r"%L\uv\cache", 2110.0, 96_000, 3, "", false),
        (Kind::PackageCaches, "Cargo", r"~\.cargo\registry\cache", 1930.0, 4_100, 2, "", false),
        (Kind::PackageCaches, "NuGet", r"%L\NuGet\v3-cache", 1610.0, 12_400, 5, "", false),
        (Kind::PackageCaches, "Yarn", r"%L\Yarn\Cache", 1420.0, 61_000, 21, "", false),
        (Kind::PackageCaches, "Gradle", r"~\.gradle\caches", 1310.0, 22_800, 8, "", false),
        (Kind::PackageCaches, "pip", r"%L\pip\Cache", 904.0, 7_300, 12, "", false),
        (Kind::PackageCaches, "Go build", r"%L\go-build", 822.0, 38_000, 4, "", false),
        (Kind::PackageCaches, "Playwright", r"%L\ms-playwright", 541.0, 2_300, 46, "", false),
        (Kind::PackageCaches, "Scoop", r"~\scoop\cache", 212.0, 38, 18, "", false),
        (Kind::Logs, "Crash dumps", r"%L\CrashDumps", 412.0, 9, 3, "", false),
        (Kind::Logs, "Windows Error Reporting", r"%L\Microsoft\Windows\WER\ReportArchive", 38.6, 52, 6, "", false),
        (Kind::Logs, "System error reports", r"C:\ProgramData\Microsoft\Windows\WER\ReportArchive", 21.2, 31, 11, "", true),
        (Kind::Logs, "Microsoft Teams", r"%R\Microsoft\Teams\logs", 12.4, 40, 0, "", false),
        (Kind::Logs, "Discord", r"%R\discord\logs", 6.8, 22, 1, "", false),
        (Kind::Logs, "NVIDIA Corporation", r"%L\NVIDIA Corporation\NvTmRep\logs", 3.1, 18, 2, "", false),
        (Kind::Logs, "Docker", r"%L\Docker\log", 2.2, 12, 1, "", false),
        (Kind::Temporary, "Temporary files", r"%L\Temp", 1840.0, 6_420, 0, "", false),
        (Kind::Temporary, "Windows temporary files", r"C:\Windows\Temp", 624.0, 1_180, 0, "", true),
        (Kind::WindowsUpdate, "Update downloads", r"C:\Windows\SoftwareDistribution\Download", 2310.0, 820, 5, "", true),
        (Kind::WindowsUpdate, "Delivery Optimization", r"C:\Windows\ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache", 1080.0, 140, 2, "", true),
        (Kind::Installers, "Docker Desktop Installer.exe", r"~\Downloads\Docker Desktop Installer.exe", 532.0, 1, 24, "", false),
        (Kind::Installers, "VSCodeUserSetup-x64-1.96.2.exe", r"~\Downloads\VSCodeUserSetup-x64-1.96.2.exe", 98.4, 1, 41, "", false),
        (Kind::Installers, "node-v22.12.0-x64.msi", r"~\Downloads\node-v22.12.0-x64.msi", 31.2, 1, 63, "", false),
        (Kind::AgentSessions, "Claude Code: Komtr", r"~\.claude\projects\C--Users-komtr-Code-Komtr", 812.0, 412, 33, "", false),
        (Kind::AgentSessions, "Claude Code: website", r"~\.claude\projects\C--Users-komtr-Code-website", 296.0, 140, 47, "", false),
        (Kind::AgentSessions, "Codex sessions", r"~\.codex\sessions", 214.0, 96, 38, "", false),
        (Kind::RecycleBin, "Recycle Bin", "Recycle Bin", 1210.0, 342, 2, "", false),
    ];

    fn expand(p: &str) -> String {
        p.replace("%L", LOCAL).replace("%R", ROAMING).replace('~', HOME)
    }

    impl Backend for Mock {
        fn candidates(&self) -> Vec<Item> {
            let removed = REMOVED.lock().clone();
            DATA.iter()
                .filter(|r| Kind::ALL.contains(&r.0))
                .map(|&(kind, name, path, mb, files, days, owner, admin)| {
                    let full = expand(path);
                    let mut it = item(kind, name, vec![PathBuf::from(&full)], true, None);
                    it.path = full;
                    it.size = if removed.contains(&it.id) { 0 } else { (mb * MB) as u64 };
                    it.files = files;
                    it.needs_admin = admin;
                    it.modified = Some(days_ago(days) - Duration::from_secs(5400));
                    if !owner.is_empty() {
                        it.owners = vec![owner.to_string()];
                    }
                    it
                })
                .collect()
        }

        fn measure(&self, item: &Item, cancel: &dyn Fn() -> bool) -> Measured {
            if !cancel() {
                std::thread::sleep(Duration::from_millis(6));
            }
            Measured { bytes: item.size, files: item.files, denied: false }
        }

        fn remove(&self, item: &Item, _cancel: &dyn Fn() -> bool) -> Outcome {
            std::thread::sleep(Duration::from_millis(220));
            REMOVED.lock().push(item.id.clone());
            let skipped = if item.kind == Kind::Temporary { 3 } else { 0 };
            Outcome { freed: item.size, failed: 0, skipped }
        }

        fn running(&self) -> HashSet<String> {
            HashSet::from(["chrome".to_string(), "explorer".to_string()])
        }

        fn elevated(&self) -> bool {
            false
        }

        fn roots(&self) -> Vec<(String, &'static str)> {
            vec![(LOCAL.into(), "%LOCALAPPDATA%"), (ROAMING.into(), "%APPDATA%"), (HOME.into(), "~")]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_and_removes_only_inside_target() {
        let root = std::env::temp_dir().join(format!("komtr-cleanup-test-{}", std::process::id()));
        let keep = root.join("keep.txt");
        let target = root.join("target");
        std::fs::create_dir_all(target.join("sub")).unwrap();
        std::fs::write(&keep, b"keep").unwrap();
        std::fs::write(target.join("a.bin"), vec![0u8; 1000]).unwrap();
        std::fs::write(target.join("sub").join("b.bin"), vec![0u8; 500]).unwrap();
        let no = || false;
        let m = fs::measure(&target, None, &no);
        assert_eq!((m.bytes, m.files), (1500, 2));
        let old = fs::measure(&target, Some(days_ago(3)), &no);
        assert_eq!(old.bytes, 0);
        let out = fs::remove(&target, true, Some(days_ago(3)), &no);
        assert_eq!(out.freed, 0);
        let out = fs::remove(&target, true, None, &no);
        assert_eq!((out.freed, out.failed), (1500, 0));
        assert!(target.exists() && fs::children(&target).is_empty());
        assert!(keep.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn mock_scan_finishes() {
        let ctx = egui::Context::default();
        scan(&ctx, true);
        std::thread::sleep(Duration::from_millis(1500));
        with(|m| {
            assert_eq!(m.phase, Phase::Done);
            assert!(m.total_found() > 0);
        });
    }

    #[test]
    fn collapses_known_roots() {
        let roots = vec![(r"C:\Users\a\AppData\Local".to_string(), "%LOCALAPPDATA%"), (r"C:\Users\a".to_string(), "~")];
        assert_eq!(display_path(r"C:\Users\a\AppData\Local\Temp", &roots), r"%LOCALAPPDATA%\Temp");
        assert_eq!(display_path(r"c:\users\a\.cargo", &roots), r"~\.cargo");
    }
}
