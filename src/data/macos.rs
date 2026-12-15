use super::{Bundle, MacMem, Proc};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};

pub struct MacHardware {
    pub name: String,
    pub chip: String,
    pub model: String,
}

fn cache_dir() -> Option<PathBuf> {
    let d = dirs::cache_dir()?.join("KomtrZ");
    std::fs::create_dir_all(&d).ok()?;
    Some(d)
}

fn json(cmd: &str, args: &[&str]) -> Option<Value> {
    let out = Command::new(cmd).args(args).output().ok()?;
    serde_json::from_slice(&out.stdout).ok()
}

pub fn model_code() -> String {
    Command::new("/usr/sbin/sysctl")
        .args(["-n", "hw.model"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

pub fn computer_name() -> Option<String> {
    let o = Command::new("/usr/sbin/scutil").args(["--get", "ComputerName"]).output().ok()?;
    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (!s.is_empty()).then_some(s)
}

pub fn hardware(model: &str) -> Option<MacHardware> {
    let cache = cache_dir().map(|d| d.join(format!("hardware-{}.json", model.replace(',', "-"))));
    let read = |v: &Value| {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let chip = if s("chip_type").is_empty() { s("cpu_type") } else { s("chip_type") };
        MacHardware { name: s("machine_name"), chip, model: s("machine_model") }
    };
    if let Some(v) = cache.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
        return Some(read(&v));
    }
    let v = json("/usr/sbin/system_profiler", &["SPHardwareDataType", "-json"])?;
    let h = v.get("SPHardwareDataType")?.get(0)?.clone();
    if let Some(p) = cache {
        let _ = std::fs::write(p, h.to_string());
    }
    Some(read(&h))
}

fn strings(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        _ => vec![],
    }
}

pub fn photo(model: &str) -> Option<PathBuf> {
    if model.is_empty() {
        return None;
    }
    let out = cache_dir()?.join(format!("machine-{}.png", model.replace(',', "-")));
    if out.exists() {
        return Some(out);
    }
    let root = Path::new("/System/Library/CoreServices/CoreTypes.bundle/Contents");
    let mut bundles = vec![root.to_path_buf()];
    if let Ok(rd) = std::fs::read_dir(root.join("Library")) {
        bundles.extend(rd.flatten().map(|e| e.path().join("Contents")));
    }
    let mut decls: HashMap<String, (Option<PathBuf>, Vec<String>)> = HashMap::new();
    let mut start = None;
    for b in &bundles {
        let plist = b.join("Info.plist");
        let Some(v) = json("/usr/bin/plutil", &["-convert", "json", "-o", "-", &plist.to_string_lossy()]) else { continue };
        for key in ["UTExportedTypeDeclarations", "UTImportedTypeDeclarations"] {
            for d in v.get(key).and_then(Value::as_array).into_iter().flatten() {
                let Some(id) = d.get("UTTypeIdentifier").and_then(Value::as_str) else { continue };
                let icon = d
                    .get("UTTypeIcons")
                    .and_then(|i| i.get("UTTypeIconFile"))
                    .or_else(|| d.get("UTTypeIconFile"))
                    .and_then(Value::as_str)
                    .map(|f| b.join("Resources").join(if f.ends_with(".icns") { f.to_string() } else { format!("{f}.icns") }))
                    .filter(|p| p.exists());
                let conforms = strings(d.get("UTTypeConformsTo"));
                if strings(d.get("UTTypeTagSpecification").and_then(|t| t.get("com.apple.device-model-code"))).iter().any(|m| m == model) {
                    start = Some(id.to_string());
                }
                let e = decls.entry(id.to_string()).or_insert((None, vec![]));
                if e.0.is_none() {
                    e.0 = icon;
                }
                e.1.extend(conforms);
            }
        }
    }
    let mut queue = vec![start.unwrap_or_else(|| "com.apple.mac".into())];
    let mut seen = std::collections::HashSet::new();
    while let Some(id) = queue.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some((icon, conforms)) = decls.get(&id) else { continue };
        if let Some(icns) = icon {
            let ok = Command::new("/usr/bin/sips")
                .args(["-s", "format", "png", "-Z", "512"])
                .arg(icns)
                .arg("--out")
                .arg(&out)
                .output()
                .is_ok_and(|o| o.status.success());
            return ok.then_some(out);
        }
        queue.extend(conforms.iter().rev().cloned());
    }
    None
}

pub fn memory() -> Option<MacMem> {
    unsafe {
        let mut st: libc::vm_statistics64 = std::mem::zeroed();
        let mut count =
            (std::mem::size_of::<libc::vm_statistics64>() / std::mem::size_of::<libc::integer_t>()) as libc::mach_msg_type_number_t;
        #[allow(deprecated)]
        let host = libc::mach_host_self();
        if libc::host_statistics64(host, libc::HOST_VM_INFO64, &mut st as *mut _ as *mut libc::integer_t, &mut count) != 0 {
            return None;
        }
        #[allow(deprecated)]
        let page = libc::vm_page_size as f64;
        let mut total: u64 = 0;
        let mut size = std::mem::size_of::<u64>();
        libc::sysctlbyname(c"hw.memsize".as_ptr(), &mut total as *mut _ as *mut libc::c_void, &mut size, std::ptr::null_mut(), 0);
        let app = (st.internal_page_count as f64 - st.purgeable_count as f64).max(0.0) * page;
        let wired = st.wire_count as f64 * page;
        let compressed = st.compressor_page_count as f64 * page;
        let cached = (st.external_page_count as f64 + st.purgeable_count as f64) * page;
        let free = (total as f64 - app - wired - compressed - cached).max(0.0);
        Some(MacMem {
            app,
            wired,
            compressed,
            cached,
            free,
            page_ins: st.pageins,
            page_outs: st.pageouts,
            swap_outs: st.swapouts,
            compressions: st.compressions,
            pressure: sysctl_int(c"kern.memorystatus_vm_pressure_level").unwrap_or(1) as u8,
        })
    }
}

fn sysctl_int(name: &std::ffi::CStr) -> Option<i32> {
    let mut v: i32 = 0;
    let mut size = std::mem::size_of::<i32>();
    let r = unsafe { libc::sysctlbyname(name.as_ptr(), &mut v as *mut _ as *mut libc::c_void, &mut size, std::ptr::null_mut(), 0) };
    (r == 0).then_some(v)
}

pub fn swap() -> Option<(f64, f64)> {
    let mut x: libc::xsw_usage = unsafe { std::mem::zeroed() };
    let mut size = std::mem::size_of::<libc::xsw_usage>();
    let r =
        unsafe { libc::sysctlbyname(c"vm.swapusage".as_ptr(), &mut x as *mut _ as *mut libc::c_void, &mut size, std::ptr::null_mut(), 0) };
    (r == 0).then_some((x.xsu_used as f64, x.xsu_total as f64))
}

pub fn bundle_path(exe: &str) -> Option<&str> {
    let i = exe.find(".app/")?;
    Some(&exe[..i + 4])
}

fn plist_str(d: &plist::Dictionary, k: &str) -> Option<String> {
    d.get(k).and_then(|v| v.as_string()).map(str::to_string).filter(|s| !s.is_empty())
}

pub fn info_plist(bundle: &str) -> Option<plist::Dictionary> {
    plist::Value::from_file(Path::new(bundle).join("Contents/Info.plist")).ok()?.into_dictionary()
}

fn bundle(path: &str) -> Arc<Bundle> {
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<Bundle>>>> = OnceLock::new();
    let mut c = CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    c.entry(path.to_string())
        .or_insert_with(|| {
            let d = info_plist(path);
            let name = d
                .as_ref()
                .and_then(|d| plist_str(d, "CFBundleDisplayName").or_else(|| plist_str(d, "CFBundleName")))
                .unwrap_or_else(|| Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
            Arc::new(Bundle { path: path.to_string(), name })
        })
        .clone()
}

fn responsible(pid: u32) -> Option<u32> {
    type F = unsafe extern "C" fn(libc::pid_t) -> libc::pid_t;
    static FN: OnceLock<Option<F>> = OnceLock::new();
    let f = FN.get_or_init(|| unsafe {
        let p = libc::dlsym(libc::RTLD_DEFAULT, c"responsibility_get_pid_responsible_for_pid".as_ptr());
        (!p.is_null()).then(|| std::mem::transmute::<*mut libc::c_void, F>(p))
    });
    let r = unsafe { (*f)?(pid as libc::pid_t) };
    (r > 0).then_some(r as u32)
}

#[repr(C)]
struct RusageV6 {
    uuid: [u8; 16],
    f: [u64; 56],
}

fn rusage(pid: u32) -> Option<RusageV6> {
    let mut info: RusageV6 = unsafe { std::mem::zeroed() };
    let r = unsafe { libc::proc_pid_rusage(pid as libc::c_int, 6, &mut info as *mut _ as *mut libc::rusage_info_t) };
    (r == 0).then_some(info)
}

fn threads(pid: u32) -> Option<u32> {
    let mut ti: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
    let n = unsafe { libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDTASKINFO, 0, &mut ti as *mut _ as *mut libc::c_void, size) };
    (n == size).then_some(ti.pti_threadnum as u32)
}

pub fn enrich(procs: &mut [Proc], dt: f64) {
    static ENERGY: OnceLock<Mutex<HashMap<u32, (u64, u64)>>> = OnceLock::new();
    let mut prev = ENERGY.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    let mut next = HashMap::with_capacity(procs.len());
    for p in procs.iter_mut() {
        p.bundle = bundle_path(&p.exe).map(bundle);
        if let Some(ri) = rusage(p.pid) {
            let (footprint, energy) = (ri.f[7], ri.f[40]);
            let _ = ri.uuid;
            if footprint > 0 {
                p.memory = footprint as f64;
            }
            p.watts = match prev.get(&p.pid) {
                Some(&(e, start)) if start == p.started && energy >= e && dt > 0.0 => Some((energy - e) as f64 / 1e9 / dt),
                _ => Some(0.0),
            };
            next.insert(p.pid, (energy, p.started));
        }
        if p.threads.is_none() {
            p.threads = threads(p.pid);
        }
    }
    *prev = next;
    let by_pid: HashMap<u32, Arc<Bundle>> = procs.iter().filter_map(|p| Some((p.pid, p.bundle.clone()?))).collect();
    for p in procs.iter_mut() {
        if p.bundle.as_ref().is_none_or(|b| b.path.starts_with("/System/Library/"))
            && let Some(b) = responsible(p.pid).filter(|r| *r != p.pid).and_then(|r| by_pid.get(&r))
        {
            p.bundle = Some(b.clone());
        }
    }
}

pub fn icon_png(path: &str, size: u32) -> Option<PathBuf> {
    let icns = match bundle_path(path).or(path.ends_with(".app").then_some(path)) {
        Some(b) => {
            let d = info_plist(b)?;
            let name = plist_str(&d, "CFBundleIconFile").or_else(|| plist_str(&d, "CFBundleIconName"))?;
            let file = if name.ends_with(".icns") { name } else { format!("{name}.icns") };
            Path::new(b).join("Contents/Resources").join(file)
        }
        None => PathBuf::from("/System/Library/CoreServices/CoreTypes.bundle/Contents/Resources/ExecutableBinaryIcon.icns"),
    };
    if !icns.exists() {
        return None;
    }
    let dir = cache_dir()?.join("icons");
    std::fs::create_dir_all(&dir).ok()?;
    let key = icns.to_string_lossy().bytes().fold(1469598103934665603u64, |h, b| (h ^ b as u64).wrapping_mul(1099511628211));
    let out = dir.join(format!("{key:016x}-{size}.png"));
    if out.exists() {
        return Some(out);
    }
    let ok = Command::new("/usr/bin/sips")
        .args(["-s", "format", "png", "-Z", &size.to_string()])
        .arg(&icns)
        .arg("--out")
        .arg(&out)
        .output()
        .is_ok_and(|o| o.status.success());
    ok.then_some(out)
}
