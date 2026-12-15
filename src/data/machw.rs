use super::{Battery, CoreKind, GpuSnap, IfaceKind, Sensor, Thermal};
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, CFTypeRef, TCFType, kCFAllocatorDefault};
use core_foundation::boolean::CFBoolean;
use core_foundation::data::CFData;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef, CFMutableDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use libc::{c_char, c_void, mach_port_t};
use std::collections::HashMap;
use std::ffi::CStr;
use std::time::Instant;

type IoObject = mach_port_t;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> CFMutableDictionaryRef;
    fn IOServiceGetMatchingServices(main: mach_port_t, matching: CFDictionaryRef, it: *mut IoObject) -> i32;
    fn IOServiceGetMatchingService(main: mach_port_t, matching: CFDictionaryRef) -> IoObject;
    fn IOIteratorNext(it: IoObject) -> IoObject;
    fn IOObjectRelease(o: IoObject) -> i32;
    fn IORegistryEntryCreateCFProperties(entry: IoObject, props: *mut CFMutableDictionaryRef, alloc: *const c_void, options: u32) -> i32;
    fn IORegistryEntryCreateCFProperty(entry: IoObject, key: CFStringRef, alloc: *const c_void, options: u32) -> CFTypeRef;
    fn IORegistryEntryFromPath(main: mach_port_t, path: *const c_char) -> IoObject;
    fn IORegistryEntryGetChildIterator(entry: IoObject, plane: *const c_char, it: *mut IoObject) -> i32;
    fn IOPSCopyExternalPowerAdapterDetails() -> CFDictionaryRef;
    fn IOHIDEventSystemClientCreate(alloc: *const c_void) -> CFTypeRef;
    fn IOHIDEventSystemClientSetMatching(client: CFTypeRef, matching: CFDictionaryRef) -> i32;
    fn IOHIDEventSystemClientCopyServices(client: CFTypeRef) -> CFArrayRef;
    fn IOHIDServiceClientCopyProperty(service: CFTypeRef, key: CFStringRef) -> CFTypeRef;
    fn IOHIDServiceClientCopyEvent(service: CFTypeRef, kind: i64, options: i32, timestamp: i64) -> CFTypeRef;
    fn IOHIDEventGetFloatValue(event: CFTypeRef, field: i32) -> f64;
}

#[link(name = "SystemConfiguration", kind = "framework")]
unsafe extern "C" {
    fn SCNetworkInterfaceCopyAll() -> CFArrayRef;
    fn SCNetworkInterfaceGetBSDName(iface: CFTypeRef) -> CFStringRef;
    fn SCNetworkInterfaceGetLocalizedDisplayName(iface: CFTypeRef) -> CFStringRef;
    fn SCNetworkInterfaceGetInterfaceType(iface: CFTypeRef) -> CFStringRef;
}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {}

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> *mut c_void;
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_msgSend();
}

struct Dict(CFDictionary);

impl Dict {
    unsafe fn create(r: CFDictionaryRef) -> Option<Self> {
        (!r.is_null()).then(|| Self(unsafe { CFDictionary::wrap_under_create_rule(r) }))
    }

    fn get(&self, k: &str) -> Option<CFType> {
        let key = CFString::new(k);
        self.0.find(key.as_CFTypeRef()).map(|p| unsafe { CFType::wrap_under_get_rule(*p) })
    }

    fn num(&self, k: &str) -> Option<f64> {
        let n = self.get(k)?.downcast::<CFNumber>()?;
        n.to_i64().map(|v| v as f64).or_else(|| n.to_f64())
    }

    fn int(&self, k: &str) -> Option<i64> {
        let n = self.get(k)?.downcast::<CFNumber>()?;
        n.to_i64().or_else(|| n.to_f64().map(|v| v as i64))
    }

    fn flag(&self, k: &str) -> bool {
        self.get(k).and_then(|v| v.downcast::<CFBoolean>()).map(bool::from).unwrap_or(false)
    }

    fn string(&self, k: &str) -> Option<String> {
        self.get(k)?.downcast::<CFString>().map(|s| s.to_string())
    }

    fn dict(&self, k: &str) -> Option<Dict> {
        self.get(k)?.downcast::<CFDictionary>().map(Dict)
    }
}

fn props(entry: IoObject) -> Option<Dict> {
    let mut d: CFMutableDictionaryRef = std::ptr::null_mut();
    let r = unsafe { IORegistryEntryCreateCFProperties(entry, &mut d, kCFAllocatorDefault, 0) };
    if r != 0 {
        return None;
    }
    unsafe { Dict::create(d as CFDictionaryRef) }
}

fn services(class: &CStr) -> Vec<IoObject> {
    let mut it: IoObject = 0;
    let mut out = vec![];
    unsafe {
        if IOServiceGetMatchingServices(0, IOServiceMatching(class.as_ptr()) as CFDictionaryRef, &mut it) != 0 {
            return out;
        }
        loop {
            let s = IOIteratorNext(it);
            if s == 0 {
                break;
            }
            out.push(s);
        }
        IOObjectRelease(it);
    }
    out
}

fn cf_string(r: CFStringRef) -> Option<String> {
    (!r.is_null()).then(|| unsafe { CFString::wrap_under_get_rule(r) }.to_string())
}

pub fn sysctl_usize(name: &CStr) -> Option<usize> {
    let mut v: i32 = 0;
    let mut size = std::mem::size_of::<i32>();
    let r = unsafe { libc::sysctlbyname(name.as_ptr(), &mut v as *mut _ as *mut c_void, &mut size, std::ptr::null_mut(), 0) };
    (r == 0 && v > 0).then_some(v as usize)
}

pub struct CpuSplit {
    pub total: f64,
    pub user: f64,
    pub system: f64,
    pub per_core: Vec<f64>,
}

pub struct CpuReader {
    prev: Vec<[u32; 4]>,
    pub kinds: Vec<CoreKind>,
    pub perf: Option<usize>,
    pub eff: Option<usize>,
}

impl CpuReader {
    pub fn new() -> Self {
        Self {
            prev: vec![],
            kinds: core_kinds(),
            perf: sysctl_usize(c"hw.perflevel0.logicalcpu"),
            eff: sysctl_usize(c"hw.perflevel1.logicalcpu"),
        }
    }

    pub fn sample(&mut self) -> Option<CpuSplit> {
        let mut count: libc::natural_t = 0;
        let mut info: libc::processor_info_array_t = std::ptr::null_mut();
        let mut n: libc::mach_msg_type_number_t = 0;
        #[allow(deprecated)]
        let host = unsafe { libc::mach_host_self() };
        if unsafe { libc::host_processor_info(host, libc::PROCESSOR_CPU_LOAD_INFO, &mut count, &mut info, &mut n) } != 0 || info.is_null() {
            return None;
        }
        let stride = libc::CPU_STATE_MAX as usize;
        let cur: Vec<[u32; 4]> = (0..count as usize)
            .map(|i| {
                let at = |s: i32| unsafe { *info.add(i * stride + s as usize) } as u32;
                [at(libc::CPU_STATE_USER), at(libc::CPU_STATE_SYSTEM), at(libc::CPU_STATE_IDLE), at(libc::CPU_STATE_NICE)]
            })
            .collect();
        #[allow(deprecated)]
        unsafe {
            libc::vm_deallocate(libc::mach_task_self(), info as libc::vm_address_t, n as usize * std::mem::size_of::<libc::integer_t>());
        }
        let prev = std::mem::replace(&mut self.prev, cur);
        if prev.len() != self.prev.len() {
            return None;
        }
        let (mut tu, mut ts, mut tt) = (0.0, 0.0, 0.0);
        let mut per_core = Vec::with_capacity(prev.len());
        for (c, p) in self.prev.iter().zip(&prev) {
            let d = |i: usize| c[i].wrapping_sub(p[i]) as f64;
            let (u, s, idle, nice) = (d(0), d(1), d(2), d(3));
            let total = u + s + idle + nice;
            per_core.push(if total > 0.0 { (u + s + nice) / total } else { 0.0 });
            tu += u + nice;
            ts += s;
            tt += total;
        }
        let (user, system) = if tt > 0.0 { (tu / tt, ts / tt) } else { (0.0, 0.0) };
        Some(CpuSplit { total: user + system, user, system, per_core })
    }
}

fn core_kinds() -> Vec<CoreKind> {
    let mut out: Vec<(i64, CoreKind)> = vec![];
    unsafe {
        let cpus = IORegistryEntryFromPath(0, c"IODeviceTree:/cpus".as_ptr());
        if cpus == 0 {
            return vec![];
        }
        let mut it: IoObject = 0;
        if IORegistryEntryGetChildIterator(cpus, c"IODeviceTree".as_ptr(), &mut it) == 0 {
            loop {
                let child = IOIteratorNext(it);
                if child == 0 {
                    break;
                }
                if let Some(d) = props(child) {
                    let id = d.int("logical-cpu-id").unwrap_or(out.len() as i64);
                    let e = d.get("cluster-type").and_then(|v| v.downcast::<CFData>()).is_some_and(|b| b.bytes().first() == Some(&b'E'));
                    out.push((id, if e { CoreKind::Efficiency } else { CoreKind::Performance }));
                }
                IOObjectRelease(child);
            }
            IOObjectRelease(it);
        }
        IOObjectRelease(cpus);
    }
    out.sort_by_key(|x| x.0);
    out.into_iter().map(|x| x.1).collect()
}

pub fn load_avg() -> Option<[f64; 3]> {
    let mut l = [0.0f64; 3];
    (unsafe { libc::getloadavg(l.as_mut_ptr(), 3) } == 3).then_some(l)
}

pub fn gpu() -> GpuSnap {
    let mut g = GpuSnap::default();
    let (mut renderer, mut tiler) = (0.0f64, 0.0f64);
    for s in services(c"IOAccelerator") {
        if let Some(d) = props(s) {
            if let Some(perf) = d.dict("PerformanceStatistics") {
                g.available = true;
                let pct = |k: &str| perf.int(k).unwrap_or(0) as f64 / 100.0;
                g.device = g.device.max(pct("Device Utilization %"));
                renderer = renderer.max(pct("Renderer Utilization %"));
                tiler = tiler.max(pct("Tiler Utilization %"));
                g.shared_used += perf.num("In use system memory").unwrap_or(0.0);
            }
            if let Some(m) = d.string("model") {
                g.name = m;
            }
            if let Some(c) = d.int("gpu-core-count") {
                g.cores = Some(c as u32);
            }
        }
        unsafe { IOObjectRelease(s) };
    }
    g.three_d = renderer;
    g.tiler = g.available.then_some(tiler);
    g
}

pub struct BatteryRead {
    pub battery: Option<Battery>,
    pub on_ac: bool,
    pub adapter_w: Option<f64>,
    pub system_in: Option<f64>,
}

pub fn battery() -> BatteryRead {
    let mut out = BatteryRead { battery: None, on_ac: true, adapter_w: None, system_in: None };
    let s = unsafe { IOServiceGetMatchingService(0, IOServiceMatching(c"AppleSmartBattery".as_ptr()) as CFDictionaryRef) };
    let d = if s != 0 {
        let d = props(s);
        unsafe { IOObjectRelease(s) };
        d
    } else {
        None
    };
    if let Some(d) = d.filter(|d| d.flag("BatteryInstalled")) {
        let int = |k: &str| d.int(k).unwrap_or(0);
        let charging = d.flag("IsCharging");
        let on_ac = d.flag("ExternalConnected");
        let raw_or = |raw: &str, k: &str| if int(raw) > 0 { int(raw) } else { int(k) };
        let (max_mah, design_mah) = (raw_or("AppleRawMaxCapacity", "MaxCapacity") as f64, int("DesignCapacity") as f64);
        let max_pct = int("MaxCapacity");
        let volts = int("Voltage") as f64 / 1000.0;
        let amps = int("Amperage") as i16 as f64 / 1000.0;
        let t = if charging { int("AvgTimeToFull") } else { int("AvgTimeToEmpty") };
        let mwh = |mah: f64| (mah > 0.0 && volts > 0.0).then_some(mah * volts);
        out.on_ac = on_ac;
        out.battery = Some(Battery {
            percent: if max_pct > 0 { (int("CurrentCapacity") as f64 / max_pct as f64).clamp(0.0, 1.0) } else { 0.0 },
            charging,
            on_ac,
            time_remaining: (t > 0 && t < 65535).then_some(t as f64 * 60.0),
            design_mwh: mwh(design_mah),
            full_mwh: mwh(max_mah),
            cycles: Some(int("CycleCount") as u32),
            temperature: Some(int("Temperature") as f64 / 100.0),
            rate_w: Some(volts * amps),
        });
        out.adapter_w = d.dict("AdapterDetails").and_then(|a| a.num("Watts")).filter(|w| *w > 0.0);
        out.system_in = d.dict("PowerTelemetryData").and_then(|p| p.num("SystemPowerIn")).filter(|p| *p > 0.0).map(|p| p / 1000.0);
        return out;
    }
    if let Some(a) = unsafe { Dict::create(IOPSCopyExternalPowerAdapterDetails()) } {
        out.adapter_w = a.num("Watts").filter(|w| *w > 0.0);
    }
    out
}

type CopyChannels = unsafe extern "C" fn(CFStringRef, CFStringRef, u64, u64, u64) -> CFDictionaryRef;
type CreateSub = unsafe extern "C" fn(*const c_void, CFMutableDictionaryRef, *mut CFMutableDictionaryRef, u64, CFTypeRef) -> *const c_void;
type CreateSamples = unsafe extern "C" fn(*const c_void, CFMutableDictionaryRef, CFTypeRef) -> CFDictionaryRef;
type CreateDelta = unsafe extern "C" fn(CFDictionaryRef, CFDictionaryRef, CFTypeRef) -> CFDictionaryRef;
type GetString = unsafe extern "C" fn(CFDictionaryRef) -> CFStringRef;
type GetInt = unsafe extern "C" fn(CFDictionaryRef, i32) -> i64;

pub struct Energy {
    pub cpu: f64,
    pub gpu: f64,
    pub ane: f64,
    pub dram: f64,
}

pub struct EnergyReader {
    create_samples: CreateSamples,
    create_delta: CreateDelta,
    channel_name: GetString,
    unit_label: GetString,
    int_value: GetInt,
    sub: *const c_void,
    subbed: CFDictionary,
    prev: Option<(CFDictionary, Instant)>,
}

unsafe impl Send for EnergyReader {}

impl EnergyReader {
    pub fn new() -> Option<Self> {
        unsafe {
            let h = libc::dlopen(c"/usr/lib/libIOReport.dylib".as_ptr(), libc::RTLD_NOW);
            if h.is_null() {
                return None;
            }
            let sym = |n: &CStr| {
                let p = libc::dlsym(h, n.as_ptr());
                (!p.is_null()).then_some(p)
            };
            let copy: CopyChannels = std::mem::transmute(sym(c"IOReportCopyChannelsInGroup")?);
            let create_sub: CreateSub = std::mem::transmute(sym(c"IOReportCreateSubscription")?);
            let create_samples: CreateSamples = std::mem::transmute(sym(c"IOReportCreateSamples")?);
            let create_delta: CreateDelta = std::mem::transmute(sym(c"IOReportCreateSamplesDelta")?);
            let channel_name: GetString = std::mem::transmute(sym(c"IOReportChannelGetChannelName")?);
            let unit_label: GetString = std::mem::transmute(sym(c"IOReportChannelGetUnitLabel")?);
            let int_value: GetInt = std::mem::transmute(sym(c"IOReportSimpleGetIntegerValue")?);
            let group = CFString::new("Energy Model");
            let channels = Dict::create(copy(group.as_concrete_TypeRef(), std::ptr::null(), 0, 0, 0))?;
            let mutable =
                core_foundation::dictionary::CFDictionaryCreateMutableCopy(kCFAllocatorDefault, 0, channels.0.as_concrete_TypeRef());
            if mutable.is_null() {
                return None;
            }
            let mut subbed: CFMutableDictionaryRef = std::ptr::null_mut();
            let sub = create_sub(std::ptr::null(), mutable, &mut subbed, 0, std::ptr::null());
            core_foundation::base::CFRelease(mutable as CFTypeRef);
            if sub.is_null() || subbed.is_null() {
                return None;
            }
            Some(Self {
                create_samples,
                create_delta,
                channel_name,
                unit_label,
                int_value,
                sub,
                subbed: CFDictionary::wrap_under_create_rule(subbed as CFDictionaryRef),
                prev: None,
            })
        }
    }

    pub fn sample(&mut self) -> Option<Energy> {
        let cur = unsafe {
            Dict::create((self.create_samples)(self.sub, self.subbed.as_concrete_TypeRef() as CFMutableDictionaryRef, std::ptr::null()))
        }?;
        let now = Instant::now();
        let prev = self.prev.replace((cur.0.clone(), now));
        let (prev, then) = prev?;
        let dt = now.duration_since(then).as_secs_f64();
        if dt <= 0.0 {
            return None;
        }
        let delta =
            unsafe { Dict::create((self.create_delta)(prev.as_concrete_TypeRef(), cur.0.as_concrete_TypeRef(), std::ptr::null())) }?;
        let items = delta.get("IOReportChannels")?.downcast::<CFArray>()?;
        let mut e = Energy { cpu: 0.0, gpu: 0.0, ane: 0.0, dram: 0.0 };
        for item in items.iter() {
            let item = *item as CFDictionaryRef;
            let Some(name) = cf_string(unsafe { (self.channel_name)(item) }) else { continue };
            let unit = cf_string(unsafe { (self.unit_label)(item) }).unwrap_or_else(|| "mJ".into());
            let raw = unsafe { (self.int_value)(item, 0) } as f64;
            let scale = if unit.starts_with('n') {
                1e-9
            } else if unit.starts_with('u') {
                1e-6
            } else {
                1e-3
            };
            let w = raw * scale / dt;
            if name.ends_with("CPU Energy") {
                e.cpu += w;
            } else if name == "GPU Energy" || name == "GPU" {
                e.gpu += w;
            } else if name.starts_with("ANE") {
                e.ane += w;
            } else if name.starts_with("DRAM") {
                e.dram += w;
            }
        }
        Some(e)
    }
}

pub struct SensorReader {
    client: CFType,
}

unsafe impl Send for SensorReader {}

impl SensorReader {
    pub fn new() -> Option<Self> {
        unsafe {
            let c = IOHIDEventSystemClientCreate(kCFAllocatorDefault);
            if c.is_null() {
                return None;
            }
            let client = CFType::wrap_under_create_rule(c);
            let matching = CFDictionary::from_CFType_pairs(&[
                (CFString::new("PrimaryUsagePage"), CFNumber::from(0xff00i32)),
                (CFString::new("PrimaryUsage"), CFNumber::from(5i32)),
            ]);
            IOHIDEventSystemClientSetMatching(c, matching.as_concrete_TypeRef());
            Some(Self { client })
        }
    }

    pub fn sample(&self) -> Vec<Sensor> {
        let arr = unsafe { IOHIDEventSystemClientCopyServices(self.client.as_CFTypeRef()) };
        if arr.is_null() {
            return vec![];
        }
        let arr: CFArray = unsafe { CFArray::wrap_under_create_rule(arr) };
        let key = CFString::new("Product");
        let mut by_name: HashMap<String, Vec<f64>> = HashMap::new();
        for s in arr.iter() {
            let s = *s as CFTypeRef;
            let name = unsafe { IOHIDServiceClientCopyProperty(s, key.as_concrete_TypeRef()) };
            if name.is_null() {
                continue;
            }
            let Some(name) = unsafe { CFType::wrap_under_create_rule(name) }.downcast::<CFString>().map(|n| n.to_string()) else {
                continue;
            };
            let ev = unsafe { IOHIDServiceClientCopyEvent(s, 15, 0, 0) };
            if ev.is_null() {
                continue;
            }
            let ev = unsafe { CFType::wrap_under_create_rule(ev) };
            let v = unsafe { IOHIDEventGetFloatValue(ev.as_CFTypeRef(), 15 << 16) };
            if v > 0.0 && v < 130.0 {
                by_name.entry(pretty_sensor(&name)).or_default().push(v);
            }
        }
        let mut out: Vec<Sensor> = by_name
            .into_iter()
            .map(|(name, v)| Sensor { group: sensor_group(&name), celsius: v.iter().sum::<f64>() / v.len() as f64, name })
            .collect();
        out.sort_by(|a, b| (a.group, &a.name).cmp(&(b.group, &b.name)));
        out
    }
}

pub fn sensor_group(raw: &str) -> &'static str {
    let n = raw.to_lowercase();
    if n.contains("die") || n.contains("cpu") || n.contains("soc") || (n.contains("pmu") && n.contains("device")) {
        "Processor"
    } else if n.contains("gpu") {
        "Graphics"
    } else if n.contains("battery") || n.contains("gas gauge") {
        "Battery"
    } else if n.contains("nand") || n.contains("ssd") {
        "Storage"
    } else {
        "Other"
    }
}

pub fn pretty_sensor(raw: &str) -> String {
    raw.replace("PMU2 ", "PMU ").replace("tdie", "Die ").replace("tdev", "Device ").replace("tcal", "Calibration").trim().to_string()
}

pub fn processor_temp(r: &[Sensor]) -> Option<f64> {
    let max = |it: &mut dyn Iterator<Item = f64>| it.fold(None, |m: Option<f64>, v| Some(m.map_or(v, |m| m.max(v))));
    max(&mut r.iter().filter(|s| s.group == "Processor").map(|s| s.celsius)).or_else(|| max(&mut r.iter().map(|s| s.celsius)))
}

pub fn thermal() -> Option<Thermal> {
    unsafe {
        let cls = objc_getClass(c"NSProcessInfo".as_ptr());
        if cls.is_null() {
            return None;
        }
        let send_id: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let send_int: unsafe extern "C" fn(*mut c_void, *mut c_void) -> isize = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let info = send_id(cls, sel_registerName(c"processInfo".as_ptr()));
        if info.is_null() {
            return None;
        }
        Some(match send_int(info, sel_registerName(c"thermalState".as_ptr())) {
            0 => Thermal::Nominal,
            1 => Thermal::Fair,
            2 => Thermal::Serious,
            _ => Thermal::Critical,
        })
    }
}

pub fn disk_io() -> Option<(u64, u64)> {
    let list = services(c"IOBlockStorageDriver");
    if list.is_empty() {
        return None;
    }
    let key = CFString::new("Statistics");
    let (mut r, mut w) = (0u64, 0u64);
    for s in list {
        let p = unsafe { IORegistryEntryCreateCFProperty(s, key.as_concrete_TypeRef(), kCFAllocatorDefault, 0) };
        if !p.is_null()
            && let Some(d) = unsafe { CFType::wrap_under_create_rule(p) }.downcast::<CFDictionary>().map(Dict)
        {
            r += d.int("Bytes (Read)").unwrap_or(0) as u64;
            w += d.int("Bytes (Write)").unwrap_or(0) as u64;
        }
        unsafe { IOObjectRelease(s) };
    }
    Some((r, w))
}

pub struct DiskIo {
    last: Option<(u64, u64, Instant)>,
}

impl DiskIo {
    pub fn new() -> Self {
        Self { last: None }
    }

    pub fn sample(&mut self) -> Option<(f64, f64, f64, f64)> {
        let (r, w) = disk_io()?;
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

pub fn interface_names() -> HashMap<String, (String, IfaceKind)> {
    let mut out = HashMap::new();
    let all = unsafe { SCNetworkInterfaceCopyAll() };
    if all.is_null() {
        return out;
    }
    let all: CFArray = unsafe { CFArray::wrap_under_create_rule(all) };
    for i in all.iter() {
        let i = *i as CFTypeRef;
        let Some(bsd) = cf_string(unsafe { SCNetworkInterfaceGetBSDName(i) }) else { continue };
        let name = cf_string(unsafe { SCNetworkInterfaceGetLocalizedDisplayName(i) }).unwrap_or_else(|| bsd.clone());
        let kind = match cf_string(unsafe { SCNetworkInterfaceGetInterfaceType(i) }).as_deref() {
            Some("IEEE80211") => IfaceKind::WiFi,
            Some("Ethernet") => IfaceKind::Ethernet,
            Some("Bridge") => IfaceKind::Virtual,
            _ => IfaceKind::Other,
        };
        out.insert(bsd, (name, kind));
    }
    out
}

pub fn fallback_interface(bsd: &str) -> (String, IfaceKind) {
    let tagged = |label: &str| format!("{label} ({bsd})");
    let p = |s: &str| bsd.starts_with(s);
    if p("lo") {
        ("Loopback".into(), IfaceKind::Loopback)
    } else if p("utun") {
        (tagged("VPN tunnel"), IfaceKind::Virtual)
    } else if p("ipsec") {
        (bsd.into(), IfaceKind::Virtual)
    } else if p("awdl") {
        (tagged("AirDrop"), IfaceKind::Other)
    } else if p("llw") {
        (tagged("Low latency WLAN"), IfaceKind::Other)
    } else if p("bridge") {
        (tagged("Bridge"), IfaceKind::Virtual)
    } else if p("anpi") {
        (tagged("Apple network"), IfaceKind::Other)
    } else if p("ap") {
        (tagged("Access point"), IfaceKind::Other)
    } else if p("gif") || p("stf") {
        (tagged("Tunnel"), IfaceKind::Other)
    } else {
        (bsd.into(), IfaceKind::Other)
    }
}

pub fn energy_mode() -> (String, bool) {
    let out = std::process::Command::new("/usr/bin/pmset").arg("-g").output().ok();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let val = |k: &str| {
        text.lines().find_map(|l| {
            let mut it = l.split_whitespace();
            (it.next() == Some(k)).then(|| it.next().and_then(|v| v.parse::<i32>().ok())).flatten()
        })
    };
    let low = val("lowpowermode") == Some(1) || val("powermode") == Some(1);
    let high = val("powermode") == Some(2);
    let mode = if low {
        "Low Power"
    } else if high {
        "High Power"
    } else {
        "Automatic"
    };
    (mode.into(), low)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensor_names_and_groups() {
        assert_eq!(pretty_sensor("PMU2 tdie3"), "PMU Die 3");
        assert_eq!(sensor_group("PMU tdev1"), "Other");
        assert_eq!(sensor_group("PMU Device 1"), "Processor");
        assert_eq!(sensor_group("gas gauge battery"), "Battery");
        let r = vec![
            Sensor { name: "NAND".into(), celsius: 60.0, group: "Storage" },
            Sensor { name: "PMU Die 1".into(), celsius: 45.0, group: "Processor" },
            Sensor { name: "PMU Die 2".into(), celsius: 48.0, group: "Processor" },
        ];
        assert_eq!(processor_temp(&r), Some(48.0));
        assert_eq!(processor_temp(&r[..1]), Some(60.0));
        assert_eq!(processor_temp(&[]), None);
    }

    #[test]
    fn readers_do_not_panic() {
        let mut c = CpuReader::new();
        let _ = c.sample();
        std::thread::sleep(std::time::Duration::from_millis(50));
        let s = c.sample().expect("second cpu sample");
        assert!(!s.per_core.is_empty() && s.total <= 1.0001);
        assert!(load_avg().is_some());
        let _ = gpu();
        let _ = battery();
        let _ = disk_io();
        let _ = interface_names();
        let _ = thermal();
        if let Some(s) = SensorReader::new() {
            let _ = s.sample();
        }
    }
}
