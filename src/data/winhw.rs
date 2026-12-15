use super::{Battery, Display, GpuSnap, PowerSnap, WakeRequest, power_mode_title};
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, GUID_DEVCLASS_BATTERY, SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
    QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
use windows::Win32::Graphics::Gdi::{DEVMODEW, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS, EnumDisplayDevicesW, EnumDisplaySettingsW};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW, PdhCollectQueryData,
    PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows::Win32::System::Power::{
    BATTERY_CAPACITY_RELATIVE, BATTERY_CHARGING, BATTERY_INFORMATION, BATTERY_QUERY_INFORMATION, BATTERY_STATUS, BATTERY_WAIT_STATUS,
    BatteryInformation, BatteryTemperature, GetSystemPowerStatus, IOCTL_BATTERY_QUERY_INFORMATION, IOCTL_BATTERY_QUERY_STATUS,
    IOCTL_BATTERY_QUERY_TAG, SYSTEM_POWER_STATUS,
};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::{HSTRING, PCWSTR};

const PDH_MORE_DATA: u32 = 0x800007D2;

pub struct GpuReader {
    query: PDH_HQUERY,
    engines: Option<PDH_HCOUNTER>,
    dedicated: Option<PDH_HCOUNTER>,
    shared: Option<PDH_HCOUNTER>,
    name: String,
    vram: f64,
}

// PDH handles may be used from the sampler thread.
unsafe impl Send for GpuReader {}

fn wide(s: &[u16]) -> String {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end]).trim().to_string()
}

fn counter_array(c: PDH_HCOUNTER) -> Vec<(String, f64)> {
    unsafe {
        let (mut size, mut count) = (0u32, 0u32);
        if PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut count, None) != PDH_MORE_DATA || size == 0 {
            return vec![];
        }
        let mut buf = vec![0u8; size as usize];
        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        if PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut count, Some(items)) != 0 {
            return vec![];
        }
        (0..count as usize)
            .map(|i| {
                let it = &*items.add(i);
                (it.szName.to_string().unwrap_or_default(), it.FmtValue.Anonymous.doubleValue)
            })
            .collect()
    }
}

impl GpuReader {
    pub fn new() -> Option<Self> {
        let (name, vram) = adapter()?;
        unsafe {
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let add = |path: &str| -> Option<PDH_HCOUNTER> {
                let mut c = PDH_HCOUNTER::default();
                (PdhAddEnglishCounterW(query, &HSTRING::from(path), 0, &mut c) == 0).then_some(c)
            };
            let r = Self {
                query,
                engines: add(r"\GPU Engine(*)\Utilization Percentage"),
                dedicated: add(r"\GPU Adapter Memory(*)\Dedicated Usage"),
                shared: add(r"\GPU Adapter Memory(*)\Shared Usage"),
                name,
                vram,
            };
            PdhCollectQueryData(query);
            Some(r)
        }
    }

    pub fn sample(&mut self) -> GpuSnap {
        unsafe { PdhCollectQueryData(self.query) };
        let mut by_type: HashMap<String, f64> = HashMap::new();
        let mut by_engine: HashMap<String, f64> = HashMap::new();
        if let Some(c) = self.engines {
            for (name, v) in counter_array(c) {
                let ty = name.rsplit("engtype_").next().unwrap_or("").to_ascii_lowercase();
                *by_type.entry(ty).or_default() += v;
                let engine = name.split_once("_luid_").map(|(_, rest)| rest.to_string()).unwrap_or(name);
                *by_engine.entry(engine).or_default() += v;
            }
        }
        let pct = |v: f64| (v / 100.0).clamp(0.0, 1.0);
        let ty = |k: &str| pct(by_type.iter().filter(|(t, _)| t.contains(k)).map(|(_, v)| *v).fold(0.0, f64::max));
        let sum = |c: Option<PDH_HCOUNTER>| c.map(|c| counter_array(c).iter().map(|(_, v)| *v).sum::<f64>()).unwrap_or(0.0);
        GpuSnap {
            available: true,
            name: self.name.clone(),
            vram: self.vram,
            device: pct(by_engine.values().copied().fold(0.0, f64::max)),
            three_d: ty("3d"),
            copy: ty("copy"),
            video_decode: ty("videodecode"),
            video_encode: ty("videoencode"),
            compute: ty("compute"),
            dedicated_used: sum(self.dedicated),
            shared_used: sum(self.shared),
            ..Default::default()
        }
    }
}

fn adapter() -> Option<(String, f64)> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut best: Option<(String, f64)> = None;
        for i in 0..8 {
            let Ok(a) = factory.EnumAdapters1(i) else { break };
            let Ok(d) = a.GetDesc1() else { continue };
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let vram = d.DedicatedVideoMemory as f64;
            if best.as_ref().is_none_or(|b| vram > b.1) {
                best = Some((wide(&d.Description), vram));
            }
        }
        best
    }
}

pub fn displays() -> Vec<Display> {
    let names = friendly_names();
    let mut out = vec![];
    unsafe {
        for i in 0..16 {
            let mut dd = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            if !EnumDisplayDevicesW(PCWSTR::null(), i, &mut dd, 0).as_bool() {
                break;
            }
            if dd.StateFlags.0 & 1 == 0 {
                continue;
            }
            let gdi = wide(&dd.DeviceName);
            let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
            if !EnumDisplaySettingsW(&HSTRING::from(gdi.as_str()), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
                continue;
            }
            let mut mon = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            let fallback = if EnumDisplayDevicesW(&HSTRING::from(gdi.as_str()), 0, &mut mon, 0).as_bool() {
                wide(&mon.DeviceString)
            } else {
                gdi.clone()
            };
            out.push(Display {
                name: names.get(&gdi).cloned().filter(|n| !n.is_empty()).unwrap_or(fallback),
                resolution: format!("{} x {}", dm.dmPelsWidth, dm.dmPelsHeight),
                refresh: if dm.dmDisplayFrequency > 1 { format!("{} Hz", dm.dmDisplayFrequency) } else { String::new() },
                main: dd.StateFlags.0 & 4 != 0,
            });
        }
    }
    out.sort_by_key(|d| !d.main);
    out
}

fn friendly_names() -> HashMap<String, String> {
    let mut map = HashMap::new();
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm).is_err() {
            return map;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None).is_err() {
            return map;
        }
        for p in paths.iter().take(np as usize) {
            let mut src = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            src.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            src.header.size = std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            src.header.adapterId = p.sourceInfo.adapterId;
            src.header.id = p.sourceInfo.id;
            let mut tgt = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            tgt.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            tgt.header.size = std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
            tgt.header.adapterId = p.targetInfo.adapterId;
            tgt.header.id = p.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut src.header) == 0 && DisplayConfigGetDeviceInfo(&mut tgt.header) == 0 {
                let name = wide(&tgt.monitorFriendlyDeviceName);
                map.insert(wide(&src.viewGdiDeviceName), if name.is_empty() { "Built-in display".into() } else { name });
            }
        }
    }
    map
}

pub struct PowerReader {
    path: Option<Vec<u16>>,
    static_info: Option<(Option<f64>, Option<f64>, Option<u32>)>,
}

impl PowerReader {
    pub fn new() -> Self {
        Self { path: battery_path(), static_info: None }
    }

    pub fn sample(&mut self, tick: u64) -> PowerSnap {
        let mut st = SYSTEM_POWER_STATUS::default();
        let ok = unsafe { GetSystemPowerStatus(&mut st).is_ok() };
        let on_ac = ok && st.ACLineStatus == 1;
        let has_battery = ok && st.BatteryFlag != 128 && st.BatteryFlag != 255;
        let mode = power_mode(on_ac);
        let mut snap =
            PowerSnap { battery: None, on_ac, saver: ok && st.SystemStatusFlag == 1, mode, requests: None, ..Default::default() };
        if !has_battery {
            return snap;
        }
        let mut b = Battery {
            percent: (st.BatteryLifePercent.min(100) as f64) / 100.0,
            charging: st.BatteryFlag & 8 != 0,
            on_ac,
            time_remaining: (st.BatteryLifeTime != u32::MAX).then_some(st.BatteryLifeTime as f64),
            ..Default::default()
        };
        if let Some(path) = &self.path
            && let Some(h) = open(path)
        {
            if let Some(tag) = query_tag(h) {
                if self.static_info.is_none() || tick.is_multiple_of(60) {
                    self.static_info = Some(info(h, tag));
                }
                if let Some((design, full, cycles)) = self.static_info {
                    b.design_mwh = design;
                    b.full_mwh = full;
                    b.cycles = cycles;
                }
                b.temperature = temperature(h, tag);
                if let Some(s) = status(h, tag) {
                    b.charging = b.charging || s.PowerState & BATTERY_CHARGING != 0;
                    if s.Rate != i32::MIN && s.Rate != 0x80000000u32 as i32 {
                        b.rate_w = Some(s.Rate as f64 / 1000.0);
                    }
                }
            }
            unsafe {
                let _ = CloseHandle(h);
            }
        }
        snap.battery = Some(b);
        snap
    }
}

fn battery_path() -> Option<Vec<u16>> {
    unsafe {
        let set = SetupDiGetClassDevsW(Some(&GUID_DEVCLASS_BATTERY), PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE).ok()?;
        let mut found = None;
        let mut did = SP_DEVICE_INTERFACE_DATA { cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
        if SetupDiEnumDeviceInterfaces(set, None, &GUID_DEVCLASS_BATTERY, 0, &mut did).is_ok() {
            let mut need = 0u32;
            let _ = SetupDiGetDeviceInterfaceDetailW(set, &did, None, 0, Some(&mut need), None);
            if need > 0 {
                let mut buf = vec![0u64; (need as usize).div_ceil(8)];
                let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
                (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
                if SetupDiGetDeviceInterfaceDetailW(set, &did, Some(detail), need, None, None).is_ok() {
                    let p = PCWSTR((*detail).DevicePath.as_ptr());
                    let mut v = p.as_wide().to_vec();
                    v.push(0);
                    found = Some(v);
                }
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
        found
    }
}

fn open(path: &[u16]) -> Option<HANDLE> {
    unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            (GENERIC_READ | GENERIC_WRITE).0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
        .ok()
    }
}

fn ioctl<I, O: Default>(h: HANDLE, code: u32, input: &I) -> Option<O> {
    let mut out = O::default();
    let mut got = 0u32;
    unsafe {
        DeviceIoControl(
            h,
            code,
            Some(input as *const I as *const _),
            std::mem::size_of::<I>() as u32,
            Some(&mut out as *mut O as *mut _),
            std::mem::size_of::<O>() as u32,
            Some(&mut got),
            None,
        )
        .ok()?;
    }
    Some(out)
}

fn query_tag(h: HANDLE) -> Option<u32> {
    let tag: u32 = ioctl(h, IOCTL_BATTERY_QUERY_TAG, &0u32)?;
    (tag != 0).then_some(tag)
}

fn info(h: HANDLE, tag: u32) -> (Option<f64>, Option<f64>, Option<u32>) {
    let q = BATTERY_QUERY_INFORMATION { BatteryTag: tag, InformationLevel: BatteryInformation, AtRate: 0 };
    let Some(i) = ioctl::<_, BATTERY_INFORMATION>(h, IOCTL_BATTERY_QUERY_INFORMATION, &q) else { return (None, None, None) };
    if i.Capabilities & BATTERY_CAPACITY_RELATIVE != 0 {
        return (None, None, (i.CycleCount > 0).then_some(i.CycleCount));
    }
    let cap = |v: u32| (v > 0 && v != u32::MAX).then_some(v as f64);
    (cap(i.DesignedCapacity), cap(i.FullChargedCapacity), (i.CycleCount > 0).then_some(i.CycleCount))
}

fn temperature(h: HANDLE, tag: u32) -> Option<f64> {
    let q = BATTERY_QUERY_INFORMATION { BatteryTag: tag, InformationLevel: BatteryTemperature, AtRate: 0 };
    let k: u32 = ioctl(h, IOCTL_BATTERY_QUERY_INFORMATION, &q)?;
    (k > 0).then(|| k as f64 / 10.0 - 273.15)
}

fn status(h: HANDLE, tag: u32) -> Option<BATTERY_STATUS> {
    let w = BATTERY_WAIT_STATUS { BatteryTag: tag, ..Default::default() };
    ioctl(h, IOCTL_BATTERY_QUERY_STATUS, &w)
}

fn power_mode(on_ac: bool) -> String {
    let value = if on_ac { "ActiveOverlayAcPowerScheme" } else { "ActiveOverlayDcPowerScheme" };
    let mut buf = [0u16; 64];
    let mut len = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes"),
            &HSTRING::from(value),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut len),
        )
    };
    if r.is_ok() { power_mode_title(&wide(&buf)).to_string() } else { "Balanced".to_string() }
}

pub fn wake_requests() -> Option<Vec<WakeRequest>> {
    let out = std::process::Command::new("powercfg").arg("/requests").creation_flags(0x0800_0000).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut reqs = vec![];
    let mut section = "";
    let mut lines = text.lines().map(str::trim).peekable();
    while let Some(line) = lines.next() {
        if line.ends_with(':') && !line.contains(' ') {
            section = line.trim_end_matches(':');
            continue;
        }
        if !matches!(section, "DISPLAY" | "SYSTEM" | "AWAYMODE" | "EXECUTION") {
            continue;
        }
        let Some(rest) = line.strip_prefix('[') else { continue };
        let Some((kind, target)) = rest.split_once(']') else { continue };
        let target = target.trim();
        let reason = lines.peek().filter(|l| !l.starts_with('[') && !l.ends_with(':')).map(|l| l.to_string()).unwrap_or_default();
        let exe = if kind == "PROCESS" { target.to_string() } else { String::new() };
        let process = target.rsplit(['\\', '/']).next().unwrap_or(target).to_string();
        reqs.push(WakeRequest { process, exe, reason, display: section == "DISPLAY" });
    }
    Some(reqs)
}
