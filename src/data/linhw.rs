use super::{Battery, Conn, CoreKind, Display, GpuSnap, IfaceKind, Sensor, Thermal, WakeRequest};
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn read(p: impl AsRef<Path>) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

fn num<T: std::str::FromStr>(p: impl AsRef<Path>) -> Option<T> {
    read(p)?.parse().ok()
}

fn entries(dir: impl AsRef<Path>) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .map(|it| it.flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())).collect())
        .unwrap_or_default();
    out.sort_by_key(|a| natural(&a.0));
    out
}

fn natural(s: &str) -> (String, u64) {
    let digits = s.len() - s.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let (head, tail) = s.split_at(s.len() - digits);
    (head.to_string(), tail.parse().unwrap_or(0))
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ticks {
    user: u64,
    system: u64,
    idle: u64,
    steal: u64,
}

impl Ticks {
    fn since(&self, p: &Ticks) -> (f64, f64, f64) {
        let d = |a: u64, b: u64| a.saturating_sub(b) as f64;
        let (u, s, i, st) = (d(self.user, p.user), d(self.system, p.system), d(self.idle, p.idle), d(self.steal, p.steal));
        let total = u + s + i + st;
        if total <= 0.0 { (0.0, 0.0, 0.0) } else { (u / total, s / total, (u + s + st) / total) }
    }
}

pub type StatTicks = (Ticks, Vec<(usize, Ticks)>);

pub fn parse_stat(text: &str) -> Option<StatTicks> {
    let mut total = None;
    let mut cores = vec![];
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let Some(rest) = it.next().and_then(|l| l.strip_prefix("cpu")) else { continue };
        let v: Vec<u64> = it.map(|x| x.parse().unwrap_or(0)).collect();
        if v.len() < 4 {
            continue;
        }
        let f = |i: usize| v.get(i).copied().unwrap_or(0);
        let t = Ticks { user: f(0) + f(1), system: f(2) + f(5) + f(6), idle: f(3) + f(4), steal: f(7) };
        if rest.is_empty() {
            total = Some(t);
        } else if let Ok(i) = rest.parse() {
            cores.push((i, t));
        }
    }
    Some((total?, cores))
}

pub struct CpuSplit {
    pub total: f64,
    pub user: f64,
    pub system: f64,
    pub per_core: Vec<f64>,
}

pub fn cpu_split(prev: &StatTicks, cur: &StatTicks) -> CpuSplit {
    let (user, system, _) = cur.0.since(&prev.0);
    let per_core =
        cur.1.iter().map(|(i, c)| prev.1.iter().find(|(j, _)| j == i).map(|(_, p)| c.since(p).2.clamp(0.0, 1.0)).unwrap_or(0.0)).collect();
    let total = (user + system).clamp(0.0, 1.0);
    CpuSplit { total, user, system, per_core }
}

pub struct CpuReader {
    prev: Option<StatTicks>,
    pub kinds: Vec<CoreKind>,
    pub perf: Option<usize>,
    pub eff: Option<usize>,
}

impl CpuReader {
    pub fn new() -> Self {
        let list = |p: &str| read(p).map(|s| parse_cpu_list(&s)).unwrap_or_default();
        let (p, e) = (list("/sys/devices/cpu_core/cpus"), list("/sys/devices/cpu_atom/cpus"));
        let kinds = core_kinds(&p, &e);
        let cores = |ids: &[usize]| {
            let set: HashSet<(Option<String>, Option<String>)> = ids
                .iter()
                .map(|i| {
                    let base = format!("/sys/devices/system/cpu/cpu{i}/topology");
                    (read(format!("{base}/physical_package_id")), read(format!("{base}/core_id")))
                })
                .collect();
            Some(set.len()).filter(|n| *n > 0)
        };
        let hybrid = !kinds.is_empty();
        Self { prev: None, perf: if hybrid { cores(&p) } else { None }, eff: if hybrid { cores(&e) } else { None }, kinds }
    }

    pub fn sample(&mut self) -> Option<CpuSplit> {
        let cur = parse_stat(&std::fs::read_to_string("/proc/stat").ok()?)?;
        let prev = self.prev.replace(cur);
        Some(cpu_split(&prev?, self.prev.as_ref()?))
    }
}

pub fn parse_cpu_list(s: &str) -> Vec<usize> {
    let mut out = vec![];
    for part in s.trim().split(',').map(str::trim).filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => {
                if let (Ok(a), Ok(b)) = (a.parse::<usize>(), b.parse::<usize>()) {
                    out.extend(a..=b);
                }
            }
            None => out.extend(part.parse::<usize>().ok()),
        }
    }
    out
}

pub fn core_kinds(perf: &[usize], eff: &[usize]) -> Vec<CoreKind> {
    if perf.is_empty() || eff.is_empty() {
        return vec![];
    }
    let n = perf.iter().chain(eff).max().map_or(0, |m| m + 1);
    (0..n).map(|i| if eff.contains(&i) { CoreKind::Efficiency } else { CoreKind::Performance }).collect()
}

pub fn parse_loadavg(s: &str) -> Option<[f64; 3]> {
    let mut it = s.split_whitespace().map(|v| v.parse::<f64>().ok());
    Some([it.next()??, it.next()??, it.next()??])
}

pub fn load_avg() -> Option<[f64; 3]> {
    parse_loadavg(&std::fs::read_to_string("/proc/loadavg").ok()?)
}

pub fn sensor_name(chip: &str, label: Option<&str>, index: u32, nth: usize) -> (String, &'static str) {
    let label = label.map(str::trim).filter(|l| !l.is_empty());
    let n = if nth > 0 { format!(" {}", nth + 1) } else { String::new() };
    let with = |prefix: &str, l: Option<&str>| match l {
        Some(l) => format!("{prefix}{n} {l}"),
        None if index > 1 => format!("{prefix}{n} {index}"),
        None => format!("{prefix}{n}"),
    };
    let c = chip.to_ascii_lowercase();
    match c.as_str() {
        "coretemp" => {
            let name = match label {
                Some(l) if l.starts_with("Package id") => match l.trim_start_matches("Package id").trim() {
                    "0" | "" => "CPU Package".to_string(),
                    id => format!("CPU Package {id}"),
                },
                Some(l) if l.starts_with("Core") => format!("CPU {l}"),
                l => with("CPU", l),
            };
            (name, "Processor")
        }
        "k10temp" | "zenpower" => {
            let name = match label {
                Some("Tdie") => "CPU Die".to_string(),
                Some(l) if l.starts_with("Tccd") => format!("CPU CCD {}", &l[4..]),
                l => with("CPU", l),
            };
            (name, "Processor")
        }
        "x86_pkg_temp" => ("CPU Package".into(), "Processor"),
        "cpu_thermal" | "cpu-thermal" | "soc_thermal" | "soc-thermal" | "cpu" | "tcpu" | "b0d4" => (with("CPU", label), "Processor"),
        "amdgpu" | "radeon" | "nouveau" | "i915" | "xe" | "nvidia" => {
            let l = label.map(|l| match l {
                "edge" => "Edge".to_string(),
                "junction" => "Junction".to_string(),
                "mem" => "Memory".to_string(),
                "vram" => "Memory".to_string(),
                l => l.to_string(),
            });
            (with("GPU", l.as_deref()), "Graphics")
        }
        "nvme" => {
            let l = label.filter(|l| *l != "Composite");
            (with("SSD", l), "Storage")
        }
        "drivetemp" => (with("Drive", None), "Storage"),
        "thinkpad" => {
            let name = with("ThinkPad", label);
            let group = label.map_or("Other", label_group);
            (name, group)
        }
        "acpitz" => (with("ACPI zone", None), "Other"),
        "spd5118" | "jc42" | "ee1004" => (with("Memory", None), "Other"),
        _ if c.starts_with("iwlwifi") || c.starts_with("mt7") || c.starts_with("ath1") || c.starts_with("rtw") || c.contains("wifi") => {
            (with("Wi-Fi", None), "Other")
        }
        _ if c.starts_with("pch_") => (with("Chipset", None), "Other"),
        _ if c.starts_with("bat") || c == "battery" => (with("Battery", None), "Battery"),
        _ => {
            let name = match label {
                Some(l) => l.to_string(),
                None => with(&chip.replace('_', " "), None),
            };
            let group = label_group(&name);
            (name, group)
        }
    }
}

fn label_group(name: &str) -> &'static str {
    let n = name.to_ascii_lowercase();
    if n.contains("cpu") || n.contains("package") || n.contains("core") || n.contains("peci") || n.contains("soc") {
        "Processor"
    } else if n.contains("gpu") {
        "Graphics"
    } else if n.contains("ssd") || n.contains("nvme") || n.contains("drive") || n.contains("hdd") {
        "Storage"
    } else if n.contains("battery") {
        "Battery"
    } else {
        "Other"
    }
}

pub fn zone_name(kind: &str, nth: usize) -> Option<(String, &'static str)> {
    let k = kind.to_ascii_lowercase();
    if k.starts_with("int3400") || k.is_empty() {
        return None;
    }
    if k.starts_with("cpu") || k.starts_with("soc") {
        return Some(sensor_name("cpu", None, 1, nth));
    }
    if let Some(n) = k.strip_prefix("tskn").or_else(|| k.strip_prefix("sen")) {
        return Some((format!("Skin {}", n.trim()).trim().to_string(), "Other"));
    }
    Some(sensor_name(kind, None, 1, nth))
}

pub fn aggregate(raw: Vec<(String, &'static str, f64)>) -> Vec<Sensor> {
    let mut by: HashMap<String, (&'static str, Vec<f64>)> = HashMap::new();
    for (name, group, c) in raw {
        if c > 0.0 && c < 130.0 {
            by.entry(name).or_insert((group, vec![])).1.push(c);
        }
    }
    let mut out: Vec<Sensor> =
        by.into_iter().map(|(name, (group, v))| Sensor { celsius: v.iter().sum::<f64>() / v.len() as f64, group, name }).collect();
    out.sort_by(|a, b| (a.group, natural(&a.name)).cmp(&(b.group, natural(&b.name))));
    out
}

pub fn processor_temp(r: &[Sensor]) -> Option<f64> {
    let max = |it: &mut dyn Iterator<Item = f64>| it.fold(None, |m: Option<f64>, v| Some(m.map_or(v, |m| m.max(v))));
    max(&mut r.iter().filter(|s| s.group == "Processor").map(|s| s.celsius)).or_else(|| max(&mut r.iter().map(|s| s.celsius)))
}

pub fn thermal_from(cpu: Option<f64>, throttled: bool) -> Option<Thermal> {
    let by_temp = match cpu? {
        c if c >= 97.0 => Thermal::Critical,
        c if c >= 90.0 => Thermal::Serious,
        c if c >= 80.0 => Thermal::Fair,
        _ => Thermal::Nominal,
    };
    Some(if throttled && matches!(by_temp, Thermal::Nominal | Thermal::Fair) { Thermal::Serious } else { by_temp })
}

fn hwmon_readings() -> Vec<(String, &'static str, f64)> {
    let mut out = vec![];
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (_, dir) in entries("/sys/class/hwmon") {
        let Some(chip) = read(dir.join("name")) else { continue };
        let temps: Vec<(u32, PathBuf)> = entries(&dir)
            .into_iter()
            .filter_map(|(f, p)| f.strip_prefix("temp")?.strip_suffix("_input")?.parse::<u32>().ok().map(|i| (i, p)))
            .collect();
        if temps.is_empty() {
            continue;
        }
        let nth = {
            let n = seen.entry(chip.clone()).or_insert(0);
            *n += 1;
            *n - 1
        };
        for (i, p) in temps {
            let Some(milli) = num::<f64>(&p) else { continue };
            let label = read(dir.join(format!("temp{i}_label")));
            let (name, group) = sensor_name(&chip, label.as_deref(), i, nth);
            out.push((name, group, milli / 1000.0));
        }
    }
    out
}

fn zone_readings() -> Vec<(String, &'static str, f64)> {
    let mut out = vec![];
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (f, dir) in entries("/sys/class/thermal") {
        if !f.starts_with("thermal_zone") {
            continue;
        }
        let (Some(kind), Some(milli)) = (read(dir.join("type")), num::<f64>(dir.join("temp"))) else { continue };
        let nth = {
            let n = seen.entry(kind.clone()).or_insert(0);
            *n += 1;
            *n - 1
        };
        if let Some((name, group)) = zone_name(&kind, nth) {
            out.push((name, group, milli / 1000.0));
        }
    }
    out
}

fn throttle_count() -> Option<u64> {
    num("/sys/devices/system/cpu/cpu0/thermal_throttle/package_throttle_count")
}

pub struct SensorReader {
    throttle: Option<u64>,
}

impl SensorReader {
    pub fn new() -> Self {
        Self { throttle: throttle_count() }
    }

    pub fn sample(&mut self, extra: Option<(String, f64)>) -> (Vec<Sensor>, Option<f64>, Option<Thermal>) {
        let mut raw = hwmon_readings();
        if raw.is_empty() {
            raw = zone_readings();
        }
        if let Some((name, c)) = extra {
            raw.push((name, "Graphics", c));
        }
        let readings = aggregate(raw);
        let cpu = processor_temp(&readings);
        let now = throttle_count();
        let throttled = matches!((self.throttle, now), (Some(a), Some(b)) if b > a);
        self.throttle = now;
        (readings, cpu, thermal_from(cpu, throttled))
    }
}

pub fn parse_uevent(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|l| {
            let (k, v) = l.split_once('=')?;
            Some((k.trim().trim_start_matches("POWER_SUPPLY_").to_ascii_lowercase(), v.trim().to_string()))
        })
        .collect()
}

pub fn battery_from(supplies: &[HashMap<String, String>]) -> (Option<Battery>, bool) {
    let get = |s: &HashMap<String, String>, k: &str| s.get(k).and_then(|v| v.parse::<f64>().ok());
    let kind = |s: &HashMap<String, String>| s.get("type").map(String::as_str).unwrap_or("").to_string();
    let bats: Vec<&HashMap<String, String>> = supplies
        .iter()
        .filter(|s| kind(s) == "Battery")
        .filter(|s| s.get("scope").is_none_or(|v| v != "Device"))
        .filter(|s| s.get("present").is_none_or(|v| v != "0"))
        .collect();
    let status = |s: &HashMap<String, String>| s.get("status").map(String::as_str).unwrap_or("").to_string();
    let charging = bats.iter().any(|b| status(b) == "Charging");
    let discharging = bats.iter().any(|b| status(b) == "Discharging");
    let adapters: Vec<_> = supplies.iter().filter(|s| kind(s) != "Battery" && s.contains_key("online")).collect();
    let on_ac = if adapters.is_empty() { !discharging } else { adapters.iter().any(|s| get(s, "online").is_some_and(|v| v > 0.0)) };
    if bats.is_empty() {
        return (None, on_ac);
    }
    let (mut now, mut full, mut design, mut rate) = (0.0, 0.0, 0.0, 0.0);
    let (mut have_energy, mut have_design, mut have_rate) = (true, true, false);
    let mut cycles: Option<u32> = None;
    let mut temp: Option<f64> = None;
    let mut caps = vec![];
    for b in &bats {
        let volts = get(b, "voltage_min_design").or_else(|| get(b, "voltage_now")).filter(|v| *v > 0.0).map(|v| v / 1e6);
        let wh = |e: &str, c: &str| get(b, e).or_else(|| Some(get(b, c)? * volts?)).map(|v| v / 1e6);
        match (wh("energy_now", "charge_now"), wh("energy_full", "charge_full")) {
            (Some(n), Some(f)) if f > 0.0 => {
                now += n;
                full += f;
            }
            _ => have_energy = false,
        }
        match wh("energy_full_design", "charge_full_design") {
            Some(d) if d > 0.0 => design += d,
            _ => have_design = false,
        }
        let watts = get(b, "power_now").map(|p| p.abs() / 1e6).or_else(|| {
            let (i, v) = (get(b, "current_now")?, get(b, "voltage_now")?);
            Some((i * v).abs() / 1e12)
        });
        if let Some(w) = watts {
            rate += w;
            have_rate = true;
        }
        if let Some(c) = get(b, "cycle_count").filter(|c| *c > 0.0) {
            cycles = Some(cycles.unwrap_or(0).max(c as u32));
        }
        if let Some(t) = get(b, "temp") {
            temp = Some(t / 10.0);
        }
        if let Some(c) = get(b, "capacity") {
            caps.push(c);
        }
    }
    let percent = if bats.len() > 1 && have_energy {
        now / full
    } else if !caps.is_empty() {
        caps.iter().sum::<f64>() / caps.len() as f64 / 100.0
    } else if have_energy {
        now / full
    } else {
        0.0
    };
    let time_remaining = (have_energy && have_rate && rate > 0.1)
        .then(|| {
            if charging {
                Some((full - now).max(0.0) / rate * 3600.0)
            } else if discharging {
                Some(now / rate * 3600.0)
            } else {
                None
            }
        })
        .flatten();
    let battery = Battery {
        percent: percent.clamp(0.0, 1.0),
        charging,
        on_ac,
        time_remaining,
        design_mwh: (have_design && design > 0.0).then_some(design * 1000.0),
        full_mwh: (have_energy && full > 0.0).then_some(full * 1000.0),
        cycles,
        temperature: temp,
        rate_w: have_rate.then_some(if discharging && !charging { -rate } else { rate }),
    };
    (Some(battery), on_ac)
}

pub fn power_supplies() -> (Option<Battery>, bool) {
    let supplies: Vec<HashMap<String, String>> = entries("/sys/class/power_supply")
        .into_iter()
        .filter_map(|(_, dir)| {
            let mut m = parse_uevent(&std::fs::read_to_string(dir.join("uevent")).ok()?);
            for k in ["type", "scope", "online", "status"] {
                if !m.contains_key(k)
                    && let Some(v) = read(dir.join(k))
                {
                    m.insert(k.into(), v);
                }
            }
            Some(m)
        })
        .collect();
    battery_from(&supplies)
}

pub fn mode_title(profile: &str) -> Option<(&'static str, bool)> {
    Some(match profile.trim() {
        "low-power" | "power" | "power-saver" => ("Power saver", true),
        "quiet" => ("Quiet", true),
        "cool" => ("Cool", false),
        "balanced" | "balance_power" | "balance_performance" | "default" => ("Balanced", false),
        "balanced-performance" => ("Balanced performance", false),
        "performance" => ("Performance", false),
        "custom" => ("Custom", false),
        _ => return None,
    })
}

pub fn energy_mode() -> (String, bool) {
    let ppd = read("/var/lib/power-profiles-daemon/state.ini")
        .and_then(|s| s.lines().find_map(|l| l.trim().strip_prefix("Profile=").map(str::to_string)));
    let cpufreq = "/sys/devices/system/cpu/cpu0/cpufreq";
    let found = read("/sys/firmware/acpi/platform_profile")
        .and_then(|p| mode_title(&p))
        .or_else(|| ppd.and_then(|p| mode_title(&p)))
        .or_else(|| read(format!("{cpufreq}/energy_performance_preference")).and_then(|p| mode_title(&p)))
        .or_else(|| (read(format!("{cpufreq}/scaling_governor")).as_deref() == Some("performance")).then_some(("Performance", false)));
    let (mode, saver) = found.unwrap_or(("Balanced", false));
    (mode.into(), saver)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Energy {
    pub cpu: f64,
    pub gpu: Option<f64>,
    pub dram: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Zone {
    Package,
    Uncore,
    Dram,
}

struct RaplZone {
    path: PathBuf,
    max: u64,
    kind: Zone,
    prev: Option<u64>,
}

pub struct Rapl {
    zones: Vec<RaplZone>,
    last: Option<Instant>,
}

impl Rapl {
    pub fn new() -> Option<Self> {
        let mut zones = vec![];
        for (name, dir) in entries("/sys/class/powercap") {
            let Some(rest) = name.strip_prefix("intel-rapl:") else { continue };
            let sub = rest.contains(':');
            let kind = match (read(dir.join("name")).as_deref(), sub) {
                (Some(n), false) if n.starts_with("package") => Zone::Package,
                (Some("dram"), _) => Zone::Dram,
                (Some("uncore"), true) => Zone::Uncore,
                _ => continue,
            };
            let path = dir.join("energy_uj");
            if num::<u64>(&path).is_none() {
                continue;
            }
            zones.push(RaplZone { path, max: num(dir.join("max_energy_range_uj")).unwrap_or(0), kind, prev: None });
        }
        zones.iter().any(|z| z.kind == Zone::Package).then_some(Self { zones, last: None })
    }

    pub fn sample(&mut self) -> Option<Energy> {
        let now = Instant::now();
        let dt = self.last.replace(now).map(|t| now.duration_since(t).as_secs_f64());
        let mut sum = |k: Zone| -> Option<f64> {
            let mut acc = None;
            for z in self.zones.iter_mut().filter(|z| z.kind == k) {
                let Some(cur) = num::<u64>(&z.path) else { continue };
                if let (Some(p), Some(dt)) = (z.prev.replace(cur), dt)
                    && dt > 0.0
                {
                    let delta = if cur >= p { cur - p } else { z.max.saturating_sub(p) + cur };
                    *acc.get_or_insert(0.0) += delta as f64 / 1e6 / dt;
                }
            }
            acc
        };
        let package = sum(Zone::Package);
        let uncore = sum(Zone::Uncore);
        let dram = sum(Zone::Dram);
        let package = package?;
        Some(Energy { cpu: (package - uncore.unwrap_or(0.0)).max(0.0), gpu: uncore, dram })
    }
}

pub fn parse_inhibitors(text: &str) -> Vec<WakeRequest> {
    let mut lines = text.lines();
    let Some(header) = lines.by_ref().find(|l| l.trim_start().starts_with("WHO")) else { return vec![] };
    let h: Vec<char> = header.chars().collect();
    let mut starts = vec![];
    for (i, c) in h.iter().enumerate() {
        if !c.is_whitespace() && (i == 0 || h[i - 1].is_whitespace()) {
            starts.push((i, h[i..].iter().take_while(|c| !c.is_whitespace()).collect::<String>()));
        }
    }
    let col = |name: &str| starts.iter().position(|(_, n)| n == name);
    let (Some(comm), Some(what), Some(why), Some(mode)) = (col("COMM"), col("WHAT"), col("WHY"), col("MODE")) else { return vec![] };
    let (who, pid) = (col("WHO"), col("PID"));
    let mut out = vec![];
    for line in lines {
        if line.trim().is_empty() {
            break;
        }
        let ch: Vec<char> = line.chars().collect();
        let field = |i: usize| -> String {
            let a = starts[i].0.min(ch.len());
            let b = starts.get(i + 1).map_or(ch.len(), |s| s.0).min(ch.len());
            ch[a..b].iter().collect::<String>().trim().to_string()
        };
        let w = field(what);
        if field(mode) != "block" || !(w.contains("sleep") || w.contains("idle")) {
            continue;
        }
        let name = field(comm);
        let process = if name.is_empty() { who.map(field).unwrap_or_default() } else { name };
        let exe = pid
            .and_then(|p| field(p).parse::<u32>().ok())
            .and_then(|p| std::fs::read_link(format!("/proc/{p}/exe")).ok())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        out.push(WakeRequest { process, exe, reason: field(why), display: w.contains("idle") });
    }
    out
}

pub fn wake_requests() -> Option<Vec<WakeRequest>> {
    let out = std::process::Command::new("systemd-inhibit").args(["--list", "--no-pager"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(parse_inhibitors(&String::from_utf8_lossy(&out.stdout)))
}

pub fn wake_poller() -> Arc<Mutex<Option<Vec<WakeRequest>>>> {
    let slot = Arc::new(Mutex::new(None));
    let s = slot.clone();
    std::thread::Builder::new()
        .name("komtr-wake".into())
        .spawn(move || {
            loop {
                *s.lock() = wake_requests();
                std::thread::sleep(Duration::from_secs(5));
            }
        })
        .ok();
    slot
}

pub fn classify(raw: &str, wireless: bool, physical: bool) -> (String, IfaceKind) {
    let tagged = |label: &str| format!("{label} ({raw})");
    let p = |s: &str| raw.starts_with(s);
    if raw == "lo" {
        ("Loopback".into(), IfaceKind::Loopback)
    } else if wireless || p("wl") {
        ("Wi-Fi".into(), IfaceKind::WiFi)
    } else if p("ww") {
        ("Cellular".into(), IfaceKind::Other)
    } else if p("tun") || p("wg") || p("tap") || p("ppp") || p("ipsec") || p("vti") || p("proton") || p("nordlynx") {
        (tagged("VPN tunnel"), IfaceKind::Virtual)
    } else if p("tailscale") {
        ("Tailscale".into(), IfaceKind::Virtual)
    } else if p("zt") {
        (tagged("ZeroTier"), IfaceKind::Virtual)
    } else if raw == "docker0" {
        ("Docker bridge".into(), IfaceKind::Virtual)
    } else if p("br-") {
        (tagged("Docker network"), IfaceKind::Virtual)
    } else if p("veth") {
        (tagged("Virtual ethernet"), IfaceKind::Virtual)
    } else if p("virbr") {
        (tagged("Virtual bridge"), IfaceKind::Virtual)
    } else if p("lxcbr") || p("lxdbr") || p("incusbr") || p("podman") || p("cni") || p("flannel") || p("cali") || p("kube") {
        (tagged("Container network"), IfaceKind::Virtual)
    } else if p("vboxnet") {
        (tagged("VirtualBox"), IfaceKind::Virtual)
    } else if p("vmnet") {
        (tagged("VMware"), IfaceKind::Virtual)
    } else if p("sit") || p("ip6tnl") || p("tunl") || p("gre") || p("erspan") || p("ip_vti") || p("ip6_vti") || p("ip6gre") {
        (tagged("Tunnel"), IfaceKind::Virtual)
    } else if p("br") || p("bridge") || p("vxlan") || p("dummy") || p("macvtap") || p("macvlan") {
        (tagged("Bridge"), IfaceKind::Virtual)
    } else if p("usb") || p("rndis") {
        (tagged("USB network"), IfaceKind::Other)
    } else if p("bond") || p("team") {
        (tagged("Bonded link"), IfaceKind::Ethernet)
    } else if p("en") || p("eth") {
        ("Ethernet".into(), IfaceKind::Ethernet)
    } else if !physical {
        (raw.into(), IfaceKind::Virtual)
    } else {
        (raw.into(), IfaceKind::from_name(raw))
    }
}

pub fn label_interfaces(list: &[(String, bool, bool)]) -> HashMap<String, (String, IfaceKind)> {
    let named: Vec<(String, (String, IfaceKind))> = list.iter().map(|(raw, w, p)| (raw.clone(), classify(raw, *w, *p))).collect();
    let mut count: HashMap<String, usize> = HashMap::new();
    for (_, (label, _)) in &named {
        *count.entry(label.clone()).or_default() += 1;
    }
    named
        .into_iter()
        .map(|(raw, (label, kind))| {
            let label = if count[&label] > 1 && !label.ends_with(')') { format!("{label} ({raw})") } else { label };
            (raw, (label, kind))
        })
        .collect()
}

pub fn interface_names() -> HashMap<String, (String, IfaceKind)> {
    let list: Vec<(String, bool, bool)> =
        entries("/sys/class/net").into_iter().map(|(n, d)| (n, d.join("wireless").exists(), d.join("device").exists())).collect();
    label_interfaces(&list)
}

pub fn iface_up_from(operstate: &str, carrier: Option<&str>) -> bool {
    match operstate.trim() {
        "up" => true,
        "unknown" => carrier.map(str::trim) == Some("1"),
        _ => false,
    }
}

pub fn iface_up(raw: &str) -> Option<bool> {
    let dir = Path::new("/sys/class/net").join(raw);
    let state = read(dir.join("operstate"))?;
    Some(iface_up_from(&state, read(dir.join("carrier")).as_deref()))
}

pub fn is_whole_disk(name: &str) -> bool {
    let letters = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase());
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if let Some(rest) = name.strip_prefix("nvme") {
        return rest.split_once('n').is_some_and(|(a, b)| digits(a) && digits(b));
    }
    if let Some(rest) = name.strip_prefix("mmcblk") {
        return digits(rest);
    }
    ["xvd", "sd", "hd", "vd"].iter().any(|p| name.strip_prefix(p).is_some_and(letters))
}

pub fn parse_diskstats(text: &str) -> (u64, u64) {
    let (mut r, mut w) = (0u64, 0u64);
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 10 || !is_whole_disk(f[2]) {
            continue;
        }
        r += f[5].parse::<u64>().unwrap_or(0) * 512;
        w += f[9].parse::<u64>().unwrap_or(0) * 512;
    }
    (r, w)
}

pub struct DiskIo {
    last: Option<(u64, u64, Instant)>,
}

impl DiskIo {
    pub fn new() -> Self {
        Self { last: None }
    }

    pub fn sample(&mut self) -> Option<(f64, f64, f64, f64)> {
        let (r, w) = parse_diskstats(&std::fs::read_to_string("/proc/diskstats").ok()?);
        let now = Instant::now();
        let (mut rr, mut wr) = (0.0, 0.0);
        if let Some((lr, lw, t)) = self.last {
            let dt = now.duration_since(t).as_secs_f64();
            if dt > 0.0 && r >= lr && w >= lw {
                rr = (r - lr) as f64 / dt;
                wr = (w - lw) as f64 / dt;
            }
        }
        self.last = Some((r, w, now));
        Some((rr, wr, r as f64, w as f64))
    }
}

pub fn skip_volume(fs: &str, mount: &str) -> bool {
    let pseudo = matches!(
        fs,
        "overlay"
            | "tmpfs"
            | "squashfs"
            | "devtmpfs"
            | "ramfs"
            | "efivarfs"
            | "nsfs"
            | "tracefs"
            | "debugfs"
            | "securityfs"
            | "configfs"
            | "fusectl"
            | "bpf"
            | "binfmt_misc"
            | "autofs"
            | "fuse.snapfuse"
            | "fuse.portal"
            | "fuse.gvfsd-fuse"
            | "fuse.lxcfs"
    );
    let hidden =
        ["/snap/", "/var/snap/", "/var/lib/docker", "/var/lib/containers", "/var/lib/snapd", "/boot", "/efi", "/dev", "/sys", "/proc"]
            .iter()
            .any(|p| mount == p.trim_end_matches('/') || mount.starts_with(&format!("{}/", p.trim_end_matches('/'))));
    mount != "/" && (pseudo || hidden)
}

pub fn volume_label(mount: &str, distro: Option<&str>) -> String {
    match mount {
        "/" => distro.filter(|d| !d.is_empty()).unwrap_or("System").to_string(),
        "/home" => "Home".into(),
        m => m.rsplit('/').find(|s| !s.is_empty()).unwrap_or(m).to_string(),
    }
}

pub fn parse_os_release(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|l| {
            let (k, v) = l.split_once('=')?;
            Some((k.trim().to_string(), v.trim().trim_matches(['"', '\'']).to_string()))
        })
        .collect()
}

pub fn os_release() -> HashMap<String, String> {
    ["/etc/os-release", "/usr/lib/os-release"]
        .iter()
        .find_map(|p| std::fs::read_to_string(p).ok())
        .map(|t| parse_os_release(&t))
        .unwrap_or_default()
}

pub fn generic(s: &str) -> bool {
    let l = s.trim().to_ascii_lowercase();
    l.is_empty()
        || l.contains("to be filled")
        || l.contains("system product name")
        || l.contains("system manufacturer")
        || l.contains("system version")
        || l.contains("not applicable")
        || l.contains("not specified")
        || l.contains("type1productconfigid")
        || matches!(l.as_str(), "default string" | "none" | "o.e.m." | "oem" | "invalid" | "x.x" | "0" | "1.0" | "0123456789" | "123456789")
}

pub fn pretty_vendor(raw: &str) -> String {
    let v = raw.trim();
    let l = v.to_ascii_lowercase();
    let known = [
        ("lenovo", "Lenovo"),
        ("asustek", "ASUS"),
        ("micro-star", "MSI"),
        ("hewlett-packard", "HP"),
        ("dell", "Dell"),
        ("gigabyte", "Gigabyte"),
        ("samsung", "Samsung"),
        ("toshiba", "Toshiba"),
        ("fujitsu", "Fujitsu"),
        ("microsoft", "Microsoft"),
        ("apple", "Apple"),
        ("innotek", "Oracle"),
        ("vmware", "VMware"),
        ("lg electronics", "LG"),
        ("acer", "Acer"),
        ("huawei", "Huawei"),
        ("xiaomi", "Xiaomi"),
        ("framework", "Framework"),
        ("intel corporation", "Intel"),
        ("google", "Google"),
    ];
    if let Some((_, n)) = known.iter().find(|(k, _)| l.starts_with(k)) {
        return n.to_string();
    }
    let mut s = v.to_string();
    for suffix in [", Inc.", " Inc.", " Corporation", " Corp.", " Co., Ltd.", " Co.,Ltd.", " Ltd.", " GmbH", " LLC"] {
        if let Some(t) = s.strip_suffix(suffix) {
            s = t.trim_end_matches(',').trim().to_string();
        }
    }
    if s.len() > 4 && s.chars().all(|c| !c.is_ascii_lowercase()) {
        let mut c = s.chars();
        s = c.next().map(|f| f.to_string() + &c.as_str().to_ascii_lowercase()).unwrap_or_default();
    }
    s
}

fn tidy_model(s: &str) -> String {
    let s = s.trim();
    if let Some((a, b)) = s.rsplit_once('_')
        && !b.is_empty()
        && a.ends_with(b)
    {
        return a.to_string();
    }
    s.to_string()
}

pub struct Dmi {
    pub vendor: String,
    pub product: String,
    pub version: String,
    pub family: String,
}

pub fn machine_names(d: &Dmi) -> (String, String, String) {
    let clean = |s: &str| if generic(s) { String::new() } else { s.trim().to_string() };
    let vendor = clean(&d.vendor);
    let manufacturer = if vendor.is_empty() { vendor } else { pretty_vendor(&vendor) };
    let (product, version, family) = (clean(&d.product), clean(&d.version), clean(&d.family));
    let friendly = manufacturer == "Lenovo" && version.chars().any(|c| c.is_ascii_alphabetic()) && version.contains(' ');
    let model = if friendly { version.trim_start_matches("Lenovo ").to_string() } else { tidy_model(&product) };
    (manufacturer, model, family)
}

pub fn dmi() -> Dmi {
    let f = |k: &str| read(format!("/sys/class/dmi/id/{k}")).unwrap_or_default();
    Dmi { vendor: f("sys_vendor"), product: f("product_name"), version: f("product_version"), family: f("product_family") }
}

pub fn parse_cpu_brand(cpuinfo: &str) -> Option<String> {
    let key = |k: &str| {
        cpuinfo.lines().find_map(|l| {
            let (a, b) = l.split_once(':')?;
            (a.trim() == k).then(|| b.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|v| !v.is_empty())
        })
    };
    key("model name").or_else(|| key("Model")).or_else(|| key("Hardware"))
}

pub fn cpu_brand() -> Option<String> {
    parse_cpu_brand(&std::fs::read_to_string("/proc/cpuinfo").ok()?)
}

pub fn edid_name(edid: &[u8]) -> Option<String> {
    for off in [54usize, 72, 90, 108] {
        let d = edid.get(off..off + 18)?;
        if d[0] == 0 && d[1] == 0 && d[3] == 0xFC {
            let s: String = d[5..].iter().take_while(|b| **b != 0x0A && **b != 0).map(|b| *b as char).collect();
            let s = s.trim().to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

pub fn connector_title(conn: &str) -> String {
    let kind = conn.rsplit_once('-').map_or(conn, |(k, _)| k);
    match kind {
        "eDP" | "LVDS" | "DSI" => "Built-in display".into(),
        "HDMI-A" | "HDMI-B" | "HDMI" => "HDMI display".into(),
        "DP" => "DisplayPort display".into(),
        "DVI-D" | "DVI-I" | "DVI-A" => "DVI display".into(),
        "VGA" => "VGA display".into(),
        "Virtual" => "Virtual display".into(),
        _ => conn.into(),
    }
}

pub fn displays() -> Vec<Display> {
    let mut out = vec![];
    for (name, dir) in entries("/sys/class/drm") {
        let Some((_, conn)) = name.split_once('-') else { continue };
        if !name.starts_with("card") || read(dir.join("status")).as_deref() != Some("connected") {
            continue;
        }
        let resolution = read(dir.join("modes")).and_then(|m| m.lines().next().map(|l| l.replace('x', " x "))).unwrap_or_default();
        let builtin = conn.starts_with("eDP") || conn.starts_with("LVDS") || conn.starts_with("DSI");
        let title =
            std::fs::read(dir.join("edid")).ok().and_then(|e| edid_name(&e)).filter(|_| !builtin).unwrap_or_else(|| connector_title(conn));
        out.push((builtin, Display { name: title, resolution, refresh: String::new(), main: false }));
    }
    out.sort_by_key(|(b, _)| !*b);
    let mut out: Vec<Display> = out.into_iter().map(|(_, d)| d).collect();
    if let Some(d) = out.first_mut() {
        d.main = true;
    }
    out
}

fn tcp_state(s: u8) -> &'static str {
    match s {
        0x01 => "ESTABLISHED",
        0x02 => "SYN SENT",
        0x03 => "SYN RECEIVED",
        0x04 => "FIN WAIT 1",
        0x05 => "FIN WAIT 2",
        0x06 => "TIME WAIT",
        0x07 => "CLOSED",
        0x08 => "CLOSE WAIT",
        0x09 => "LAST ACK",
        0x0A => "LISTEN",
        0x0B => "CLOSING",
        _ => "-",
    }
}

fn hex_addr(s: &str) -> Option<String> {
    let (ip, port) = s.split_once(':')?;
    let ip = u32::from_str_radix(ip, 16).ok()?;
    let port = u16::from_str_radix(port, 16).ok()?;
    Some(format!("{}:{port}", std::net::Ipv4Addr::from(ip.to_ne_bytes())))
}

pub fn parse_proc_tcp(text: &str) -> Vec<(String, String, &'static str, u64)> {
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 10 {
                return None;
            }
            let state = tcp_state(u8::from_str_radix(f[3], 16).ok()?);
            let remote = if state == "LISTEN" { "*".to_string() } else { hex_addr(f[2])? };
            Some((hex_addr(f[1])?, remote, state, f[9].parse().ok()?))
        })
        .collect()
}

fn socket_owners() -> HashMap<u64, u32> {
    let mut map = HashMap::new();
    for (name, dir) in entries("/proc") {
        let Ok(pid) = name.parse::<u32>() else { continue };
        let Ok(fds) = std::fs::read_dir(dir.join("fd")) else { continue };
        for fd in fds.flatten() {
            if let Ok(link) = std::fs::read_link(fd.path())
                && let Some(inode) = link.to_str().and_then(|s| s.strip_prefix("socket:[")?.strip_suffix(']')?.parse::<u64>().ok())
            {
                map.insert(inode, pid);
            }
        }
    }
    map
}

pub fn tcp_connections() -> Vec<Conn> {
    let Ok(text) = std::fs::read_to_string("/proc/net/tcp") else { return vec![] };
    let rows = parse_proc_tcp(&text);
    if rows.is_empty() {
        return vec![];
    }
    let owners = socket_owners();
    rows.into_iter()
        .map(|(local, remote, state, inode)| Conn { local, remote, state, pid: owners.get(&inode).copied().unwrap_or(0) })
        .collect()
}

pub fn pci_name(ids: &str, vendor: u32, device: u32) -> Option<String> {
    let v = format!("{vendor:04x}");
    let d = format!("{device:04x}");
    let mut in_vendor = false;
    for line in ids.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if !line.starts_with('\t') {
            if in_vendor {
                return None;
            }
            in_vendor = line.starts_with(&v) && line[v.len()..].starts_with(' ');
            continue;
        }
        if in_vendor && !line.starts_with("\t\t") {
            let l = &line[1..];
            if l.starts_with(&d) && l[d.len()..].starts_with(' ') {
                let name = l[d.len()..].trim();
                let pretty = match (name.find('['), name.rfind(']')) {
                    (Some(a), Some(b)) if b > a => name[a + 1..b].trim(),
                    _ => name,
                };
                let brand = vendor_name(vendor);
                return Some(if brand.is_empty() || pretty.starts_with(brand) { pretty.to_string() } else { format!("{brand} {pretty}") });
            }
        }
    }
    None
}

pub fn vendor_name(vendor: u32) -> &'static str {
    match vendor {
        0x8086 => "Intel",
        0x1002 | 0x1022 => "AMD",
        0x10de => "NVIDIA",
        0x1af4 => "Virtio",
        0x1234 => "QEMU",
        0x15ad => "VMware",
        0x80ee => "VirtualBox",
        0x1414 => "Microsoft",
        0x5143 => "Qualcomm",
        0x13b5 => "ARM",
        _ => "",
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NvSample {
    pub util: f64,
    pub used: f64,
    pub total: f64,
    pub name: String,
    pub temp: Option<f64>,
}

pub fn parse_nvidia_smi(text: &str) -> Option<NvSample> {
    let line = text.lines().find(|l| !l.trim().is_empty())?;
    let f: Vec<&str> = line.split(',').map(str::trim).collect();
    let n = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok());
    Some(NvSample {
        util: n(0)? / 100.0,
        used: n(1).unwrap_or(0.0) * 1024.0 * 1024.0,
        total: n(2).unwrap_or(0.0) * 1024.0 * 1024.0,
        name: f.get(3).map(|s| s.to_string()).unwrap_or_default(),
        temp: n(4),
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Vendor {
    Amd,
    Intel,
    Nvidia,
    Other,
}

struct Card {
    drm: PathBuf,
    dev: PathBuf,
    vendor: Vendor,
    name: String,
    vram: f64,
}

pub struct GpuReader {
    card: Option<Card>,
    rc6: Option<(PathBuf, f64, Instant)>,
    nvidia: Option<Arc<Mutex<Option<NvSample>>>>,
}

fn suspended(dev: &Path) -> bool {
    read(dev.join("power/runtime_status")).as_deref() == Some("suspended")
}

fn find_in_path(bin: &str) -> Option<PathBuf> {
    std::env::var_os("PATH")
        .and_then(|p| std::env::split_paths(&p).map(|d| d.join(bin)).find(|p| p.is_file()))
        .or_else(|| ["/usr/bin", "/usr/local/bin", "/bin"].iter().map(|d| Path::new(d).join(bin)).find(|p| p.is_file()))
}

impl GpuReader {
    pub fn new() -> Self {
        let ids = ["/usr/share/misc/pci.ids", "/usr/share/hwdata/pci.ids", "/usr/share/pci.ids"]
            .iter()
            .find_map(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default();
        let hex = |p: PathBuf| read(p).and_then(|s| u32::from_str_radix(s.trim_start_matches("0x"), 16).ok());
        let mut cards = vec![];
        for (name, drm) in entries("/sys/class/drm") {
            if !name.strip_prefix("card").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
                continue;
            }
            let dev = drm.join("device");
            if !read(dev.join("class")).is_some_and(|c| c.starts_with("0x03")) {
                continue;
            }
            let (Some(vid), Some(did)) = (hex(dev.join("vendor")), hex(dev.join("device"))) else { continue };
            let vendor = match vid {
                0x1002 => Vendor::Amd,
                0x8086 => Vendor::Intel,
                0x10de => Vendor::Nvidia,
                _ => Vendor::Other,
            };
            let product = read(dev.join("product_name")).filter(|p| !generic(p));
            let name = product.or_else(|| pci_name(&ids, vid, did)).unwrap_or_else(|| {
                let v = vendor_name(vid);
                if v.is_empty() { "Graphics".into() } else { format!("{v} Graphics") }
            });
            let vram = num::<f64>(dev.join("mem_info_vram_total")).unwrap_or(0.0);
            let boot = read(dev.join("boot_vga")).as_deref() == Some("1");
            cards.push((boot, Card { drm, dev, vendor, name, vram }));
        }
        let smi = cards.iter().any(|(_, c)| c.vendor == Vendor::Nvidia).then(|| find_in_path("nvidia-smi")).flatten();
        let rank = |c: &Card| match c.vendor {
            Vendor::Nvidia if smi.is_some() => 3.0e15,
            _ => c.vram,
        };
        cards.sort_by(|a, b| (rank(&b.1), b.0).partial_cmp(&(rank(&a.1), a.0)).unwrap_or(std::cmp::Ordering::Equal));
        let card = cards.into_iter().next().map(|(_, c)| c);
        let nvidia = match (&card, smi) {
            (Some(c), Some(bin)) if c.vendor == Vendor::Nvidia => Some(nvidia_poller(bin, c.dev.clone())),
            _ => None,
        };
        let rc6 = card.as_ref().filter(|c| c.vendor == Vendor::Intel).and_then(|c| {
            [c.drm.join("gt/gt0/rc6_residency_ms"), c.drm.join("power/rc6_residency_ms"), c.dev.join("tile0/gt0/gtidle/idle_residency_ms")]
                .into_iter()
                .find_map(|p| num::<f64>(&p).map(|v| (p, v, Instant::now())))
        });
        Self { card, rc6, nvidia }
    }

    pub fn temperature(&self) -> Option<f64> {
        self.nvidia.as_ref().and_then(|n| n.lock().as_ref().and_then(|s| s.temp))
    }

    pub fn sample(&mut self) -> GpuSnap {
        let Some(c) = &self.card else { return GpuSnap::default() };
        let mut g = GpuSnap { available: true, name: c.name.clone(), vram: c.vram, ..Default::default() };
        match c.vendor {
            Vendor::Amd if !suspended(&c.dev) => {
                g.device = num::<f64>(c.dev.join("gpu_busy_percent")).map(|v| (v / 100.0).clamp(0.0, 1.0)).unwrap_or(0.0);
                g.dedicated_used = num(c.dev.join("mem_info_vram_used")).unwrap_or(0.0);
                g.shared_used = num(c.dev.join("mem_info_gtt_used")).unwrap_or(0.0);
            }
            Vendor::Intel => {
                if let Some((path, prev, then)) = &mut self.rc6
                    && let Some(cur) = num::<f64>(&*path)
                {
                    let now = Instant::now();
                    let dt = now.duration_since(*then).as_secs_f64() * 1000.0;
                    if dt > 0.0 && cur >= *prev {
                        g.device = (1.0 - (cur - *prev) / dt).clamp(0.0, 1.0);
                    }
                    (*prev, *then) = (cur, now);
                }
            }
            Vendor::Nvidia => {
                if let Some(s) = self.nvidia.as_ref().and_then(|n| n.lock().clone()) {
                    g.device = s.util.clamp(0.0, 1.0);
                    g.dedicated_used = s.used;
                    if s.total > 0.0 {
                        g.vram = s.total;
                    }
                    if !s.name.is_empty() {
                        g.name = s.name;
                    }
                }
            }
            _ => {}
        }
        g.three_d = g.device;
        g
    }
}

fn nvidia_poller(bin: PathBuf, dev: PathBuf) -> Arc<Mutex<Option<NvSample>>> {
    let slot: Arc<Mutex<Option<NvSample>>> = Arc::new(Mutex::new(None));
    let s = slot.clone();
    std::thread::Builder::new()
        .name("komtr-nvidia".into())
        .spawn(move || {
            loop {
                let sample = if suspended(&dev) {
                    s.lock().clone().map(|p| NvSample { util: 0.0, temp: None, ..p })
                } else {
                    std::process::Command::new(&bin)
                        .args([
                            "--query-gpu=utilization.gpu,memory.used,memory.total,name,temperature.gpu",
                            "--format=csv,noheader,nounits",
                        ])
                        .output()
                        .ok()
                        .filter(|o| o.status.success())
                        .and_then(|o| parse_nvidia_smi(&String::from_utf8_lossy(&o.stdout)))
                };
                *s.lock() = sample;
                std::thread::sleep(Duration::from_secs(3));
            }
        })
        .ok();
    slot
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAT_A: &str = "cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 50 0 25 400 25 0 0 0 0 0\ncpu1 50 0 25 400 25 0 0 0 0 0\nintr 1 2 3\nctxt 99\nprocs_running 3\n";
    const STAT_B: &str = "cpu  160 20 80 880 60 10 10 0 0 0\ncpu0 110 20 45 420 30 5 5 0 0 0\ncpu1 50 0 35 460 30 5 5 0 0 0\n";

    #[test]
    fn stat_split_matches_mac_semantics() {
        let a = parse_stat(STAT_A).unwrap();
        let b = parse_stat(STAT_B).unwrap();
        assert_eq!(a.1.len(), 2);
        let s = cpu_split(&a, &b);
        assert!((s.user - 80.0 / 220.0).abs() < 1e-9);
        assert!((s.system - 50.0 / 220.0).abs() < 1e-9);
        assert!((s.total - 130.0 / 220.0).abs() < 1e-9);
        assert!((s.per_core[0] - 110.0 / 135.0).abs() < 1e-9);
        assert!((s.per_core[1] - 20.0 / 85.0).abs() < 1e-9);
    }

    #[test]
    fn cpu_lists_and_hybrid_kinds() {
        assert_eq!(parse_cpu_list("0-3,8,10-11\n"), vec![0, 1, 2, 3, 8, 10, 11]);
        assert!(parse_cpu_list("").is_empty());
        let k = core_kinds(&parse_cpu_list("0-3"), &parse_cpu_list("4-7"));
        assert_eq!(k.len(), 8);
        assert_eq!(k[0], CoreKind::Performance);
        assert_eq!(k[7], CoreKind::Efficiency);
        assert!(core_kinds(&[0, 1], &[]).is_empty());
    }

    #[test]
    fn loadavg() {
        assert_eq!(parse_loadavg("0.52 1.25 2.00 2/1234 5678\n"), Some([0.52, 1.25, 2.0]));
        assert_eq!(parse_loadavg("garbage"), None);
    }

    #[test]
    fn sensor_names_and_groups() {
        assert_eq!(sensor_name("coretemp", Some("Package id 0"), 1, 0), ("CPU Package".into(), "Processor"));
        assert_eq!(sensor_name("coretemp", Some("Package id 1"), 1, 1), ("CPU Package 1".into(), "Processor"));
        assert_eq!(sensor_name("coretemp", Some("Core 4"), 6, 0), ("CPU Core 4".into(), "Processor"));
        assert_eq!(sensor_name("k10temp", Some("Tctl"), 1, 0), ("CPU Tctl".into(), "Processor"));
        assert_eq!(sensor_name("k10temp", Some("Tdie"), 2, 0), ("CPU Die".into(), "Processor"));
        assert_eq!(sensor_name("k10temp", Some("Tccd1"), 3, 0), ("CPU CCD 1".into(), "Processor"));
        assert_eq!(sensor_name("nvme", Some("Composite"), 1, 0), ("SSD".into(), "Storage"));
        assert_eq!(sensor_name("nvme", Some("Sensor 1"), 2, 1), ("SSD 2 Sensor 1".into(), "Storage"));
        assert_eq!(sensor_name("amdgpu", Some("edge"), 1, 0), ("GPU Edge".into(), "Graphics"));
        assert_eq!(sensor_name("acpitz", None, 1, 0), ("ACPI zone".into(), "Other"));
        assert_eq!(sensor_name("acpitz", None, 2, 0), ("ACPI zone 2".into(), "Other"));
        assert_eq!(sensor_name("iwlwifi_1", None, 1, 0), ("Wi-Fi".into(), "Other"));
        assert_eq!(sensor_name("pch_cannonlake", None, 1, 0), ("Chipset".into(), "Other"));
        assert_eq!(sensor_name("BAT0", None, 1, 0), ("Battery".into(), "Battery"));
        assert_eq!(sensor_name("dell_smm", Some("CPU"), 1, 0), ("CPU".into(), "Processor"));
        assert_eq!(sensor_name("thinkpad", None, 3, 0), ("ThinkPad 3".into(), "Other"));
        assert_eq!(sensor_name("it8689", None, 2, 0), ("it8689 2".into(), "Other"));
        assert_eq!(zone_name("x86_pkg_temp", 0), Some(("CPU Package".into(), "Processor")));
        assert_eq!(zone_name("INT3400 Thermal", 0), None);
        assert_eq!(zone_name("TSKN", 0).map(|z| z.1), Some("Other"));
    }

    #[test]
    fn sensors_aggregate_and_thermal() {
        let r = aggregate(vec![
            ("CPU Core 0".into(), "Processor", 50.0),
            ("CPU Core 0".into(), "Processor", 54.0),
            ("CPU Package".into(), "Processor", 61.0),
            ("SSD".into(), "Storage", 70.0),
            ("Bogus".into(), "Other", 0.0),
            ("Bogus".into(), "Other", 200.0),
        ]);
        assert_eq!(r.len(), 3);
        assert_eq!(r.iter().find(|s| s.name == "CPU Core 0").unwrap().celsius, 52.0);
        assert_eq!(processor_temp(&r), Some(61.0));
        assert_eq!(processor_temp(&r[2..]), Some(70.0));
        assert_eq!(thermal_from(Some(60.0), false), Some(Thermal::Nominal));
        assert_eq!(thermal_from(Some(85.0), false), Some(Thermal::Fair));
        assert_eq!(thermal_from(Some(60.0), true), Some(Thermal::Serious));
        assert_eq!(thermal_from(Some(99.0), false), Some(Thermal::Critical));
        assert_eq!(thermal_from(None, true), None);
    }

    const BAT0: &str = "POWER_SUPPLY_NAME=BAT0\nPOWER_SUPPLY_TYPE=Battery\nPOWER_SUPPLY_STATUS=Discharging\nPOWER_SUPPLY_PRESENT=1\n\
        POWER_SUPPLY_CYCLE_COUNT=123\nPOWER_SUPPLY_VOLTAGE_MIN_DESIGN=11580000\nPOWER_SUPPLY_VOLTAGE_NOW=12000000\n\
        POWER_SUPPLY_POWER_NOW=8000000\nPOWER_SUPPLY_ENERGY_FULL_DESIGN=57000000\nPOWER_SUPPLY_ENERGY_FULL=51300000\n\
        POWER_SUPPLY_ENERGY_NOW=40000000\nPOWER_SUPPLY_CAPACITY=78\n";
    const AC_OFF: &str = "POWER_SUPPLY_NAME=AC\nPOWER_SUPPLY_TYPE=Mains\nPOWER_SUPPLY_ONLINE=0\n";
    const AC_ON: &str = "POWER_SUPPLY_NAME=AC\nPOWER_SUPPLY_TYPE=Mains\nPOWER_SUPPLY_ONLINE=1\n";
    const MOUSE: &str =
        "POWER_SUPPLY_NAME=hidpp_battery_0\nPOWER_SUPPLY_TYPE=Battery\nPOWER_SUPPLY_SCOPE=Device\nPOWER_SUPPLY_CAPACITY=20\n";
    const CHARGE_BAT: &str = "POWER_SUPPLY_TYPE=Battery\nPOWER_SUPPLY_STATUS=Charging\nPOWER_SUPPLY_VOLTAGE_MIN_DESIGN=7600000\n\
        POWER_SUPPLY_VOLTAGE_NOW=8000000\nPOWER_SUPPLY_CURRENT_NOW=1000000\nPOWER_SUPPLY_CHARGE_FULL_DESIGN=5000000\n\
        POWER_SUPPLY_CHARGE_FULL=4000000\nPOWER_SUPPLY_CHARGE_NOW=2000000\nPOWER_SUPPLY_CAPACITY=50\n";

    #[test]
    fn battery_on_battery_energy_units() {
        let (b, on_ac) = battery_from(&[parse_uevent(BAT0), parse_uevent(AC_OFF), parse_uevent(MOUSE)]);
        let b = b.unwrap();
        assert!(!on_ac && !b.on_ac && !b.charging);
        assert!((b.percent - 0.78).abs() < 1e-9);
        assert_eq!(b.design_mwh, Some(57000.0));
        assert_eq!(b.full_mwh, Some(51300.0));
        assert!((b.health().unwrap() - 0.9).abs() < 1e-9);
        assert_eq!(b.cycles, Some(123));
        assert_eq!(b.rate_w, Some(-8.0));
        assert!((b.time_remaining.unwrap() - 40.0 / 8.0 * 3600.0).abs() < 1e-6);
    }

    #[test]
    fn battery_charging_charge_units() {
        let (b, on_ac) = battery_from(&[parse_uevent(CHARGE_BAT), parse_uevent(AC_ON)]);
        let b = b.unwrap();
        assert!(on_ac && b.charging);
        assert!((b.full_mwh.unwrap() - 30400.0).abs() < 1e-6);
        assert!((b.design_mwh.unwrap() - 38000.0).abs() < 1e-6);
        assert_eq!(b.rate_w, Some(8.0));
        assert!(b.time_remaining.unwrap() > 0.0);
    }

    #[test]
    fn no_battery_desktop() {
        let (b, on_ac) = battery_from(&[parse_uevent(MOUSE)]);
        assert!(b.is_none() && on_ac);
        assert!(battery_from(&[]).1);
    }

    #[test]
    fn power_profiles() {
        assert_eq!(mode_title("low-power\n"), Some(("Power saver", true)));
        assert_eq!(mode_title("balance_performance"), Some(("Balanced", false)));
        assert_eq!(mode_title("performance"), Some(("Performance", false)));
        assert_eq!(mode_title("???"), None);
    }

    const INHIBIT: &str = "WHO                          UID  USER PID  COMM            WHAT                                                     WHY                                       MODE
ModemManager                 0    root 1028 ModemManager    sleep                                                    ModemManager needs to reset devices       delay
Unattended Upgrades Shutdown 0    root 1190 unattended-upgr shutdown                                                 Stop ongoing upgrades                     delay
lit                          1000 lit  2238 gsd-media-keys  handle-power-key:handle-suspend-key:handle-hibernate-key GNOME handling keypresses                 block
Firefox                      1000 lit  4242 firefox         idle                                                     video-playing                             block
caffeine                     1000 lit  4343 caffeine        sleep                                                    Keep awake                                block

5 inhibitors listed.
";

    #[test]
    fn inhibitors_parse() {
        let r = parse_inhibitors(INHIBIT);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].process, "firefox");
        assert_eq!(r[0].reason, "video-playing");
        assert!(r[0].display);
        assert_eq!(r[1].process, "caffeine");
        assert!(!r[1].display);
        assert!(parse_inhibitors("").is_empty());
    }

    #[test]
    fn interface_labels() {
        let list: Vec<(String, bool, bool)> = [
            ("lo", false, false),
            ("wlp2s0", true, true),
            ("enp0s31f6", false, true),
            ("enx00e04c", false, true),
            ("tun0", false, false),
            ("wg0", false, false),
            ("docker0", false, false),
            ("br-1a2b3c", false, false),
            ("veth12ab", false, false),
            ("virbr0", false, false),
            ("mystery", false, false),
        ]
        .iter()
        .map(|(a, b, c)| (a.to_string(), *b, *c))
        .collect();
        let m = label_interfaces(&list);
        assert_eq!(m["lo"], ("Loopback".into(), IfaceKind::Loopback));
        assert_eq!(m["wlp2s0"], ("Wi-Fi".into(), IfaceKind::WiFi));
        assert_eq!(m["enp0s31f6"], ("Ethernet (enp0s31f6)".into(), IfaceKind::Ethernet));
        assert_eq!(m["enx00e04c"], ("Ethernet (enx00e04c)".into(), IfaceKind::Ethernet));
        assert_eq!(m["tun0"], ("VPN tunnel (tun0)".into(), IfaceKind::Virtual));
        assert_eq!(m["wg0"].0, "VPN tunnel (wg0)");
        assert_eq!(m["docker0"], ("Docker bridge".into(), IfaceKind::Virtual));
        assert_eq!(m["br-1a2b3c"].1, IfaceKind::Virtual);
        assert_eq!(m["veth12ab"].1, IfaceKind::Virtual);
        assert_eq!(m["virbr0"].1, IfaceKind::Virtual);
        assert_eq!(m["mystery"], ("mystery".into(), IfaceKind::Virtual));
        assert_eq!(classify("eth0", false, true), ("Ethernet".into(), IfaceKind::Ethernet));
        assert!(iface_up_from("up\n", None));
        assert!(!iface_up_from("down", Some("0")));
        assert!(iface_up_from("unknown", Some("1\n")));
        assert!(!iface_up_from("unknown", None));
        assert!(!iface_up_from("dormant", Some("1")));
    }

    const DISKSTATS: &str = "   7       0 loop0 100 0 2000 10 0 0 0 0 0 10 10
 259       0 nvme0n1 1000 10 20000 300 500 20 8000 400 0 500 700
 259       1 nvme0n1p1 900 10 18000 250 400 20 6000 300 0 400 550
   8       0 sda 10 0 100 5 20 0 300 5 0 10 10
   8       1 sda1 10 0 100 5 20 0 300 5 0 10 10
 253       0 dm-0 50 0 5000 20 50 0 5000 20 0 40 40
 179       0 mmcblk0 1 0 4 0 0 0 0 0 0 0 0
 179       1 mmcblk0p1 1 0 4 0 0 0 0 0 0 0 0
   1       0 ram0 1 0 999 0 0 0 999 0 0 0 0
";

    #[test]
    fn diskstats_whole_disks_only() {
        assert!(
            is_whole_disk("nvme0n1") && is_whole_disk("sda") && is_whole_disk("vdb") && is_whole_disk("xvda") && is_whole_disk("mmcblk0")
        );
        assert!(!is_whole_disk("nvme0n1p2") && !is_whole_disk("sda1") && !is_whole_disk("loop3") && !is_whole_disk("dm-0"));
        assert!(!is_whole_disk("mmcblk0boot0") && !is_whole_disk("nvme0c0n1") && !is_whole_disk("ram0") && !is_whole_disk("zram0"));
        assert_eq!(parse_diskstats(DISKSTATS), ((20000 + 100 + 4) * 512, (8000 + 300) * 512));
    }

    #[test]
    fn volumes_and_os_release() {
        assert!(skip_volume("squashfs", "/snap/core22/1234"));
        assert!(skip_volume("ext4", "/snap/firefox/common"));
        assert!(skip_volume("overlay", "/var/lib/docker/overlay2/abc/merged"));
        assert!(skip_volume("tmpfs", "/tmp"));
        assert!(skip_volume("vfat", "/boot/efi"));
        assert!(!skip_volume("overlay", "/"));
        assert!(!skip_volume("ext4", "/"));
        assert!(!skip_volume("ext4", "/home"));
        assert!(!skip_volume("vfat", "/media/lit/USB STICK"));
        assert!(!skip_volume("ext4", "/devdata"));
        let os = parse_os_release("NAME=\"Ubuntu\"\nVERSION_ID=\"22.04\"\nPRETTY_NAME=\"Ubuntu 22.04.4 LTS\"\nID=ubuntu\n");
        assert_eq!(os["PRETTY_NAME"], "Ubuntu 22.04.4 LTS");
        assert_eq!(volume_label("/", os.get("NAME").map(String::as_str)), "Ubuntu");
        assert_eq!(volume_label("/", None), "System");
        assert_eq!(volume_label("/home", None), "Home");
        assert_eq!(volume_label("/media/lit/USB STICK", None), "USB STICK");
        assert_eq!(volume_label("/mnt/data/", None), "data");
    }

    #[test]
    fn machine_names_from_dmi() {
        let d = |v: &str, p: &str, ver: &str, f: &str| Dmi { vendor: v.into(), product: p.into(), version: ver.into(), family: f.into() };
        assert_eq!(
            machine_names(&d("LENOVO", "21AHCTO1WW", "ThinkPad T14 Gen 3", "ThinkPad T14 Gen 3")),
            ("Lenovo".into(), "ThinkPad T14 Gen 3".into(), "ThinkPad T14 Gen 3".into())
        );
        assert_eq!(machine_names(&d("Dell Inc.", "XPS 13 9310", "", "XPS")), ("Dell".into(), "XPS 13 9310".into(), "XPS".into()));
        assert_eq!(machine_names(&d("ASUSTeK COMPUTER INC.", "ZenBook UX425EA_UX425EA", "1.0", "ZenBook")).1, "ZenBook UX425EA");
        assert_eq!(
            machine_names(&d("System manufacturer", "System Product Name", "System Version", "To be filled by O.E.M.")),
            (String::new(), String::new(), String::new())
        );
        assert_eq!(
            machine_names(&d("HP", "HP EliteBook 840 G8 Notebook PC", "", "103C_5336AN HP EliteBook")).1,
            "HP EliteBook 840 G8 Notebook PC"
        );
        assert_eq!(pretty_vendor("TOSHIBA"), "Toshiba");
        assert_eq!(pretty_vendor("Micro-Star International Co., Ltd."), "MSI");
        assert_eq!(pretty_vendor("Framework"), "Framework");
        assert_eq!(pretty_vendor("QEMU"), "QEMU");
        assert_eq!(pretty_vendor("Tuxedo Computers GmbH"), "Tuxedo Computers");
        let info = super::super::MachineInfo {
            host: String::new(),
            manufacturer: "Lenovo".into(),
            model: "ThinkPad T14 Gen 3".into(),
            family: String::new(),
            form: super::super::FormFactor::Laptop,
            os: String::new(),
            os_build: String::new(),
            cpu_brand: String::new(),
            cores_physical: 0,
            cores_logical: 0,
            memory: 0.0,
            displays: vec![],
            photo: None,
            photo_source: String::new(),
        };
        assert_eq!(info.display_model(), "Lenovo ThinkPad T14 Gen 3");
    }

    #[test]
    fn cpu_brand_from_cpuinfo() {
        let text = "processor\t: 0\nvendor_id\t: GenuineIntel\nmodel name\t: 12th Gen Intel(R) Core(TM)  i7-1265U\nflags\t: fpu\n";
        assert_eq!(parse_cpu_brand(text).as_deref(), Some("12th Gen Intel(R) Core(TM) i7-1265U"));
        assert_eq!(
            parse_cpu_brand("processor : 0\nModel : Raspberry Pi 4 Model B Rev 1.4\n").as_deref(),
            Some("Raspberry Pi 4 Model B Rev 1.4")
        );
        assert_eq!(parse_cpu_brand(""), None);
    }

    #[test]
    fn edid_and_connectors() {
        let mut e = vec![0u8; 128];
        e[72..77].copy_from_slice(&[0, 0, 0, 0xFC, 0]);
        e[77..77 + 13].copy_from_slice(b"DELL U2720Q\n ");
        assert_eq!(edid_name(&e).as_deref(), Some("DELL U2720Q"));
        assert_eq!(edid_name(&[0u8; 16]), None);
        assert_eq!(connector_title("eDP-1"), "Built-in display");
        assert_eq!(connector_title("HDMI-A-1"), "HDMI display");
        assert_eq!(connector_title("DP-3"), "DisplayPort display");
    }

    #[test]
    fn proc_net_tcp() {
        let text = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:0277 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 12345 1 0000000000000000 100 0 0 10 0
   1: 0F02000A:A1B2 2E1A1A8E:01BB 01 00000000:00000000 00:00000000 00000000  1000        0 67890 1 0000000000000000 20 4 30 10 -1
";
        let r = parse_proc_tcp(text);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0], ("127.0.0.1:631".into(), "*".into(), "LISTEN", 12345));
        assert_eq!(r[1], ("10.0.2.15:41394".into(), "142.26.26.46:443".into(), "ESTABLISHED", 67890));
    }

    const PCI_IDS: &str = "# comment
1002  Advanced Micro Devices, Inc. [AMD/ATI]
\t1681  Rembrandt [Radeon 680M]
\t73ff  Navi 23 [Radeon RX 6600/6600 XT/6600M]
\t\t1043 05e1  Some subsystem
8086  Intel Corporation
\t46a6  Alder Lake-P GT2 [Iris Xe Graphics]
\t3e9b  CoffeeLake-H GT2 [UHD Graphics 630]
10de  NVIDIA Corporation
\t2560  GA106M [GeForce RTX 3060 Mobile / Max-Q]
1234  Technical Corp.
\t1111  QEMU Virtual Video Controller
";

    #[test]
    fn gpu_names_and_nvidia_smi() {
        assert_eq!(pci_name(PCI_IDS, 0x1002, 0x1681).as_deref(), Some("AMD Radeon 680M"));
        assert_eq!(pci_name(PCI_IDS, 0x8086, 0x46a6).as_deref(), Some("Intel Iris Xe Graphics"));
        assert_eq!(pci_name(PCI_IDS, 0x10de, 0x2560).as_deref(), Some("NVIDIA GeForce RTX 3060 Mobile / Max-Q"));
        assert_eq!(pci_name(PCI_IDS, 0x1234, 0x1111).as_deref(), Some("QEMU Virtual Video Controller"));
        assert_eq!(pci_name(PCI_IDS, 0x8086, 0x9999), None);
        let s = parse_nvidia_smi("37, 1024, 6144, NVIDIA GeForce RTX 3060 Laptop GPU, 55\n").unwrap();
        assert!((s.util - 0.37).abs() < 1e-9);
        assert_eq!(s.used, 1024.0 * 1024.0 * 1024.0);
        assert_eq!(s.total, 6144.0 * 1024.0 * 1024.0);
        assert_eq!(s.name, "NVIDIA GeForce RTX 3060 Laptop GPU");
        assert_eq!(s.temp, Some(55.0));
        assert!(parse_nvidia_smi("[N/A], 0, 0, x").is_none());
    }

    #[test]
    fn readers_do_not_panic() {
        let mut c = CpuReader::new();
        let _ = c.sample();
        std::thread::sleep(Duration::from_millis(50));
        let s = c.sample().expect("second cpu sample");
        assert!(!s.per_core.is_empty() && s.total <= 1.0001);
        assert!(load_avg().is_some());
        let _ = SensorReader::new().sample(None);
        let _ = power_supplies();
        let _ = energy_mode();
        let _ = Rapl::new().and_then(|mut r| r.sample());
        let _ = interface_names();
        let _ = DiskIo::new().sample();
        let _ = displays();
        let _ = tcp_connections();
        let _ = GpuReader::new().sample();
        let _ = dmi();
        let _ = cpu_brand();
        let _ = os_release();
    }
}
