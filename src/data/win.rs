use super::{Conn, FormFactor};
use std::collections::HashMap;
use std::net::Ipv4Addr;
use windows::Win32::Foundation::{CloseHandle, FILETIME};
use windows::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_ALL};
use windows::Win32::Networking::WinSock::AF_INET;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW, PdhCollectQueryData,
    PdhGetFormattedCounterValue, PdhOpenQueryW,
};
use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::SystemInformation::{GetSystemFirmwareTable, RSMB};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::{HSTRING, PCWSTR};

pub struct WinMemory {
    pub modified: f64,
    pub standby: f64,
    pub free: f64,
    pub commit_used: f64,
    pub commit_limit: f64,
    pub paged_pool: f64,
    pub nonpaged_pool: f64,
    pub threads: u64,
    pub handles: u64,
    pub processes: u64,
}

struct Pdh {
    query: PDH_HQUERY,
    modified: Option<PDH_HCOUNTER>,
    standby: Vec<PDH_HCOUNTER>,
    free: Option<PDH_HCOUNTER>,
    queue: Option<PDH_HCOUNTER>,
}

pub struct WinExtras {
    last_times: Option<(u64, u64, u64)>,
    pdh: Option<Pdh>,
}

// PDH handles are plain kernel-side handles and may be used from the sampler thread.
unsafe impl Send for WinExtras {}

fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

impl Pdh {
    fn open() -> Option<Self> {
        unsafe {
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let add = |path: &str| -> Option<PDH_HCOUNTER> {
                let mut c = PDH_HCOUNTER::default();
                (PdhAddEnglishCounterW(query, &HSTRING::from(path), 0, &mut c) == 0).then_some(c)
            };
            let standby = [
                r"\Memory\Standby Cache Core Bytes",
                r"\Memory\Standby Cache Normal Priority Bytes",
                r"\Memory\Standby Cache Reserve Bytes",
            ]
            .iter()
            .filter_map(|p| add(p))
            .collect();
            let pdh = Self {
                query,
                modified: add(r"\Memory\Modified Page List Bytes"),
                standby,
                free: add(r"\Memory\Free & Zero Page List Bytes"),
                queue: add(r"\System\Processor Queue Length"),
            };
            PdhCollectQueryData(query);
            Some(pdh)
        }
    }

    fn value(c: Option<PDH_HCOUNTER>) -> Option<f64> {
        let c = c?;
        unsafe {
            let mut v = PDH_FMT_COUNTERVALUE::default();
            (PdhGetFormattedCounterValue(c, PDH_FMT_DOUBLE, None, &mut v) == 0).then_some(v.Anonymous.doubleValue)
        }
    }
}

impl WinExtras {
    pub fn new() -> Self {
        Self { last_times: None, pdh: Pdh::open() }
    }

    pub fn cpu_split(&mut self) -> Option<(f64, f64)> {
        let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()? };
        let now = (ft(idle), ft(kernel), ft(user));
        let prev = self.last_times.replace(now)?;
        let di = now.0.saturating_sub(prev.0) as f64;
        let dk = now.1.saturating_sub(prev.1) as f64;
        let du = now.2.saturating_sub(prev.2) as f64;
        let total = dk + du;
        if total <= 0.0 {
            return None;
        }
        Some(((du / total).clamp(0.0, 1.0), ((dk - di) / total).clamp(0.0, 1.0)))
    }

    pub fn memory(&mut self) -> Option<WinMemory> {
        let mut pi = PERFORMANCE_INFORMATION { cb: std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32, ..Default::default() };
        unsafe { GetPerformanceInfo(&mut pi, pi.cb).ok()? };
        let page = pi.PageSize as f64;
        let pdh = self.pdh.as_ref();
        if let Some(p) = pdh {
            unsafe { PdhCollectQueryData(p.query) };
        }
        let modified = pdh.and_then(|p| Pdh::value(p.modified)).unwrap_or(0.0);
        let standby = pdh.map(|p| p.standby.iter().filter_map(|c| Pdh::value(Some(*c))).sum()).unwrap_or(0.0);
        let free = pdh.and_then(|p| Pdh::value(p.free)).unwrap_or_else(|| (pi.PhysicalAvailable as f64 * page - standby).max(0.0));
        Some(WinMemory {
            modified,
            standby,
            free,
            commit_used: pi.CommitTotal as f64 * page,
            commit_limit: pi.CommitLimit as f64 * page,
            paged_pool: pi.KernelPaged as f64 * page,
            nonpaged_pool: pi.KernelNonpaged as f64 * page,
            threads: pi.ThreadCount as u64,
            handles: pi.HandleCount as u64,
            processes: pi.ProcessCount as u64,
        })
    }

    pub fn queue_length(&self) -> Option<f64> {
        self.pdh.as_ref().and_then(|p| Pdh::value(p.queue))
    }

    pub fn thread_counts(&self) -> HashMap<u32, u32> {
        let mut out = HashMap::new();
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
            let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            if Process32FirstW(snap, &mut e).is_ok() {
                loop {
                    out.insert(e.th32ProcessID, e.cntThreads);
                    if Process32NextW(snap, &mut e).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
        out
    }

    pub fn tcp_connections(&self) -> Vec<Conn> {
        let mut out = vec![];
        unsafe {
            let mut size = 0u32;
            GetExtendedTcpTable(None, &mut size, true, AF_INET.0 as u32, TCP_TABLE_OWNER_PID_ALL, 0);
            if size == 0 {
                return out;
            }
            let mut buf = vec![0u8; size as usize + 1024];
            size = buf.len() as u32;
            if GetExtendedTcpTable(Some(buf.as_mut_ptr().cast()), &mut size, true, AF_INET.0 as u32, TCP_TABLE_OWNER_PID_ALL, 0) != 0 {
                return out;
            }
            let count = u32::from_ne_bytes(buf[0..4].try_into().unwrap()) as usize;
            let rows = buf.as_ptr().add(4).cast::<MIB_TCPROW_OWNER_PID>();
            for i in 0..count {
                let r = std::ptr::read_unaligned(rows.add(i));
                let addr = |a: u32, p: u32| format!("{}:{}", Ipv4Addr::from(a.to_ne_bytes()), u16::from_be((p & 0xFFFF) as u16));
                out.push(Conn {
                    local: addr(r.dwLocalAddr, r.dwLocalPort),
                    remote: if r.dwState == 2 { "*".into() } else { addr(r.dwRemoteAddr, r.dwRemotePort) },
                    state: tcp_state(r.dwState),
                    pid: r.dwOwningPid,
                });
            }
        }
        out
    }
}

fn tcp_state(s: u32) -> &'static str {
    match s {
        1 => "CLOSED",
        2 => "LISTEN",
        3 => "SYN SENT",
        4 => "SYN RECEIVED",
        5 => "ESTABLISHED",
        6 => "FIN WAIT 1",
        7 => "FIN WAIT 2",
        8 => "CLOSE WAIT",
        9 => "CLOSING",
        10 => "LAST ACK",
        11 => "TIME WAIT",
        12 => "DELETE TCB",
        _ => "-",
    }
}

pub fn chassis_form() -> Option<FormFactor> {
    let table = unsafe {
        let size = GetSystemFirmwareTable(RSMB, 0, None);
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if GetSystemFirmwareTable(RSMB, 0, Some(&mut buf)) == 0 {
            return None;
        }
        buf
    };
    super::chassis_from_smbios(table.get(8..)?)
}
