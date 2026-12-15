use super::*;
use sysinfo::{
    CpuRefreshKind, Disks, InterfaceOperationalState, Networks, Pid, ProcessRefreshKind, ProcessesToUpdate, Product, System, UpdateKind,
    Users,
};

pub struct LiveSource {
    sys: System,
    disks: Disks,
    nets: Networks,
    users: Users,
    me: Option<sysinfo::Uid>,
    total_read: f64,
    total_written: f64,
    latency: super::LatencyProbe,
    #[cfg(windows)]
    win: super::win::WinExtras,
    #[cfg(windows)]
    gpu: Option<super::winhw::GpuReader>,
    #[cfg(windows)]
    power: super::winhw::PowerReader,
    #[cfg(windows)]
    wake: std::sync::Arc<parking_lot::Mutex<Option<Vec<super::WakeRequest>>>>,
    #[cfg(target_os = "macos")]
    mac: MacReaders,
    #[cfg(target_os = "linux")]
    lin: LinReaders,
}

#[cfg(target_os = "linux")]
struct LinReaders {
    cpu: super::linhw::CpuReader,
    sensors: super::linhw::SensorReader,
    sensor_snap: SensorSnap,
    disk: super::linhw::DiskIo,
    gpu: super::linhw::GpuReader,
    rapl: Option<super::linhw::Rapl>,
    energy_last: Option<super::linhw::Energy>,
    supply: Option<(Option<Battery>, bool)>,
    mode: (String, bool),
    names: std::collections::HashMap<String, (String, IfaceKind)>,
    distro: Option<String>,
    wake: std::sync::Arc<parking_lot::Mutex<Option<Vec<super::WakeRequest>>>>,
}

#[cfg(target_os = "macos")]
struct MacReaders {
    cpu: super::machw::CpuReader,
    energy: Option<super::machw::EnergyReader>,
    sensors: Option<super::machw::SensorReader>,
    disk: super::machw::DiskIo,
    names: std::collections::HashMap<String, (String, IfaceKind)>,
    sensor_snap: SensorSnap,
    battery: Option<super::machw::BatteryRead>,
    mode: (String, bool),
    energy_last: Option<super::machw::Energy>,
}

impl LiveSource {
    pub fn new() -> Self {
        let mut sys = System::new().expect("sysinfo system");
        sys.refresh_cpu_specifics(CpuRefreshKind::everything());
        sys.refresh_memory();
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, proc_kind());
        let me = sysinfo::get_current_pid().ok().and_then(|p| sys.process(p)).and_then(|p| p.user_id().cloned());
        Self {
            sys,
            disks: Disks::new_with_refreshed_list().unwrap_or_else(|_| Disks::new().expect("disks")),
            nets: Networks::new_with_refreshed_list().unwrap_or_else(|_| Networks::new().expect("networks")),
            users: Users::new_with_refreshed_list().unwrap_or_else(|_| Users::new().expect("users")),
            me,
            total_read: 0.0,
            total_written: 0.0,
            latency: super::LatencyProbe::new(),
            #[cfg(windows)]
            win: super::win::WinExtras::new(),
            #[cfg(windows)]
            gpu: super::winhw::GpuReader::new(),
            #[cfg(windows)]
            power: super::winhw::PowerReader::new(),
            #[cfg(windows)]
            wake: wake_poller(),
            #[cfg(target_os = "macos")]
            mac: MacReaders {
                cpu: super::machw::CpuReader::new(),
                energy: super::machw::EnergyReader::new(),
                sensors: super::machw::SensorReader::new(),
                disk: super::machw::DiskIo::new(),
                names: Default::default(),
                sensor_snap: Default::default(),
                battery: None,
                mode: (String::new(), false),
                energy_last: None,
            },
            #[cfg(target_os = "linux")]
            lin: LinReaders {
                cpu: super::linhw::CpuReader::new(),
                sensors: super::linhw::SensorReader::new(),
                sensor_snap: Default::default(),
                disk: super::linhw::DiskIo::new(),
                gpu: super::linhw::GpuReader::new(),
                rapl: super::linhw::Rapl::new(),
                energy_last: None,
                supply: None,
                mode: (String::new(), false),
                names: Default::default(),
                distro: super::linhw::os_release().remove("NAME"),
                wake: super::linhw::wake_poller(),
            },
        }
    }

    fn user_name(&self, uid: Option<&sysinfo::Uid>) -> String {
        match uid {
            Some(u) => self.users.get_user_by_id(u).map(|u| u.name().to_string()).unwrap_or_else(|| "SYSTEM".into()),
            None => "SYSTEM".into(),
        }
    }
}

fn proc_kind() -> ProcessRefreshKind {
    ProcessRefreshKind::nothing()
        .with_cpu()
        .with_memory()
        .with_disk_usage()
        .with_exe(UpdateKind::OnlyIfNotSet)
        .with_user(UpdateKind::OnlyIfNotSet)
}

fn hidden_interface(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["-wfp", "-qos", "filter-", "packet scheduler", "lightweight", "npcap", "teredo", "isatap", "6to4", "pseudo-interface"]
        .iter()
        .any(|k| n.contains(k))
        || n.starts_with("local area connection*")
}

impl Source for LiveSource {
    fn name(&self) -> &'static str {
        "Live"
    }

    fn machine(&mut self) -> MachineInfo {
        let ok = |r: Result<String, sysinfo::Error>| r.ok().map(|s| s.trim().to_string()).unwrap_or_default();
        #[cfg(windows)]
        let form = super::win::chassis_form().unwrap_or(FormFactor::Unknown);
        #[cfg(target_os = "linux")]
        let form = std::fs::read_to_string("/sys/class/dmi/id/chassis_type")
            .ok()
            .and_then(|s| s.trim().parse::<u8>().ok())
            .map(FormFactor::from_smbios_chassis)
            .unwrap_or(FormFactor::Unknown);
        #[cfg(not(any(windows, target_os = "linux")))]
        let form = FormFactor::Unknown;
        let cpus = self.sys.cpus();
        #[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(unused_mut))]
        let mut m = MachineInfo {
            host: System::host_name().unwrap_or_else(|_| "This PC".into()),
            manufacturer: ok(Product::vendor_name()),
            model: ok(Product::name()),
            family: ok(Product::family()),
            form,
            os: System::long_os_version().or_else(|_| System::name()).unwrap_or_default(),
            os_build: System::kernel_version().unwrap_or_default(),
            cpu_brand: cpus.first().map(|c| c.brand().trim().to_string()).unwrap_or_default(),
            cores_physical: System::physical_core_count().unwrap_or(cpus.len()),
            cores_logical: cpus.len(),
            memory: self.sys.total_memory() as f64,
            #[cfg(windows)]
            displays: super::winhw::displays(),
            #[cfg(not(windows))]
            displays: vec![],
            photo: None,
            photo_source: String::new(),
        };
        #[cfg(target_os = "macos")]
        {
            let code = super::macos::model_code();
            if let Some(name) = super::macos::computer_name() {
                m.host = name;
            }
            if let Some(hw) = super::macos::hardware(&code) {
                if !hw.name.is_empty() {
                    m.form = if hw.name.contains("MacBook") {
                        FormFactor::Laptop
                    } else if hw.name.contains("mini") {
                        FormFactor::Mini
                    } else if hw.name.contains("iMac") {
                        FormFactor::AllInOne
                    } else if hw.name.contains("Pro") {
                        FormFactor::Tower
                    } else {
                        FormFactor::Desktop
                    };
                    m.family = hw.model.clone();
                    m.model = hw.name;
                }
                if !hw.chip.is_empty() {
                    m.cpu_brand = hw.chip;
                }
            }
            m.photo = super::macos::photo(&code);
            if m.photo.is_some() {
                m.photo_source = "macOS".into();
            }
        }
        #[cfg(target_os = "linux")]
        {
            use super::linhw;
            let (manufacturer, model, family) = linhw::machine_names(&linhw::dmi());
            (m.manufacturer, m.model, m.family) = (manufacturer, model, family);
            if let Some(brand) = linhw::cpu_brand() {
                m.cpu_brand = brand;
            }
            if m.host.is_empty() || m.host == "This PC" {
                m.host = std::fs::read_to_string("/etc/hostname").map(|h| h.trim().to_string()).unwrap_or(m.host);
            }
            if let Some(pretty) = linhw::os_release().remove("PRETTY_NAME").filter(|p| !p.is_empty()) {
                m.os = pretty;
            }
            m.displays = linhw::displays();
            if m.form == FormFactor::Unknown && linhw::power_supplies().0.is_some() {
                m.form = FormFactor::Laptop;
            }
        }
        if let Some((png, vendor)) = crate::features::machine_photo::cached() {
            m.photo = Some(png);
            m.photo_source = vendor;
        }
        m
    }

    fn sample(&mut self, dt: f64, tick: u64) -> Sample {
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        self.sys.refresh_processes_specifics(ProcessesToUpdate::All, true, proc_kind());
        self.disks.refresh(true);
        self.nets.refresh(true);
        if tick % 60 == 59 {
            self.users.refresh();
        }

        let ncpu = self.sys.cpus().len().max(1) as f64;
        let per_core: Vec<f64> = self.sys.cpus().iter().map(|c| (c.usage() as f64 / 100.0).clamp(0.0, 1.0)).collect();
        let total = (self.sys.global_cpu_usage() as f64 / 100.0).clamp(0.0, 1.0);
        #[cfg(windows)]
        let (user, kernel) = self.win.cpu_split().unwrap_or((total, 0.0));
        #[cfg(not(windows))]
        let (user, kernel) = (total, 0.0);
        #[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(unused_mut))]
        let mut cpu = CpuSnap {
            total,
            user,
            kernel,
            per_core,
            freq_mhz: self.sys.cpus().first().map(|c| c.frequency()).unwrap_or(0),
            ..Default::default()
        };
        #[cfg(target_os = "macos")]
        {
            if let Some(s) = self.mac.cpu.sample() {
                cpu.total = s.total;
                cpu.user = s.user;
                cpu.kernel = s.system;
                cpu.per_core = s.per_core;
            }
            cpu.kinds = self.mac.cpu.kinds.clone();
            cpu.perf_cores = self.mac.cpu.perf;
            cpu.eff_cores = self.mac.cpu.eff;
        }
        #[cfg(target_os = "linux")]
        {
            if let Some(s) = self.lin.cpu.sample() {
                cpu.total = s.total;
                cpu.user = s.user;
                cpu.kernel = s.system;
                if s.per_core.len() == cpu.per_core.len() {
                    cpu.per_core = s.per_core;
                }
            }
            if self.lin.cpu.kinds.len() == cpu.per_core.len() {
                cpu.kinds = self.lin.cpu.kinds.clone();
                cpu.perf_cores = self.lin.cpu.perf;
                cpu.eff_cores = self.lin.cpu.eff;
            }
        }

        let total_mem = self.sys.total_memory() as f64;
        let available = self.sys.available_memory() as f64;
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut mem = MemSnap {
            total: total_mem,
            available,
            in_use: total_mem - available,
            free: available,
            swap_total: self.sys.total_swap() as f64,
            swap_used: self.sys.used_swap() as f64,
            commit_used: total_mem - available + self.sys.used_swap() as f64,
            commit_limit: total_mem + self.sys.total_swap() as f64,
            ..Default::default()
        };
        #[cfg(target_os = "macos")]
        {
            mem.mac = super::macos::memory();
            if let Some(m) = &mem.mac {
                mem.available = (total_mem - m.app - m.wired - m.compressed).max(0.0);
            }
            if let Some((used, total)) = super::macos::swap() {
                mem.swap_used = used;
                mem.swap_total = total;
            }
        }
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut sys =
            SysSnap { uptime: System::uptime().unwrap_or(0) as f64, process_count: self.sys.processes().len(), ..Default::default() };
        #[cfg(windows)]
        {
            if let Some(w) = self.win.memory() {
                mem.modified = w.modified;
                mem.standby = w.standby;
                mem.free = w.free;
                mem.in_use = (total_mem - w.modified - w.standby - w.free).max(0.0);
                mem.commit_used = w.commit_used;
                mem.commit_limit = w.commit_limit;
                mem.paged_pool = w.paged_pool;
                mem.nonpaged_pool = w.nonpaged_pool;
                sys.thread_count = Some(w.threads);
                sys.handle_count = Some(w.handles);
                sys.process_count = w.processes as usize;
            }
            sys.queue_length = self.win.queue_length();
        }
        #[cfg(target_os = "macos")]
        {
            sys.load_avg = super::machw::load_avg();
        }
        #[cfg(target_os = "linux")]
        {
            sys.load_avg = super::linhw::load_avg();
        }

        #[cfg(windows)]
        let threads = self.win.thread_counts();
        let mut procs = Vec::with_capacity(self.sys.processes().len());
        for (pid, p) in self.sys.processes() {
            if p.thread_kind().is_some() {
                continue;
            }
            let du = p.disk_usage();
            #[cfg(windows)]
            let t = threads.get(&pid.as_u32()).copied();
            #[cfg(not(windows))]
            let t = p.tasks().map(|t| t.len() as u32).filter(|n| *n > 0);
            procs.push(Proc {
                pid: pid.as_u32(),
                parent: p.parent().map(Pid::as_u32),
                name: p.name().to_string_lossy().into_owned(),
                exe: p.exe().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default(),
                user: self.user_name(p.user_id()),
                mine: self.me.is_some() && p.user_id() == self.me.as_ref(),
                cpu: if cfg!(target_os = "macos") {
                    (p.cpu_usage() as f64 / 100.0).clamp(0.0, ncpu)
                } else {
                    (p.cpu_usage() as f64 / 100.0 / ncpu).clamp(0.0, 1.0)
                },
                memory: p.memory() as f64,
                threads: t,
                read_rate: du.read_bytes as f64 / dt,
                write_rate: du.written_bytes as f64 / dt,
                started: p.start_time(),
                bundle: None,
                watts: None,
            });
        }
        #[cfg(target_os = "macos")]
        super::macos::enrich(&mut procs, dt);

        let mut read = 0.0;
        let mut written = 0.0;
        let mut volumes = vec![];
        #[cfg(target_os = "linux")]
        let mut seen_dev = std::collections::HashSet::new();
        #[cfg(target_os = "linux")]
        let mut disks: Vec<&sysinfo::Disk> = self.disks.iter().collect();
        #[cfg(target_os = "linux")]
        disks.sort_by_key(|d| d.mount_point().as_os_str().len());
        #[cfg(not(target_os = "linux"))]
        let disks = self.disks.iter();
        for d in disks {
            let u = d.usage();
            read += u.read_bytes as f64;
            written += u.written_bytes as f64;
            if d.total_space() == 0 {
                continue;
            }
            #[cfg(target_os = "linux")]
            let label = {
                let (mount, fs) = (d.mount_point().to_string_lossy(), d.file_system().to_string_lossy());
                let dev = d.name().to_string_lossy();
                if super::linhw::skip_volume(&fs, &mount)
                    || !d.mount_point().is_dir()
                    || !seen_dev.insert(if dev.starts_with("/dev/") { dev.into_owned() } else { format!("{fs}:{}", d.total_space()) })
                {
                    continue;
                }
                super::linhw::volume_label(&mount, self.lin.distro.as_deref())
            };
            #[cfg(not(target_os = "linux"))]
            let label = d.name().to_string_lossy().into_owned();
            volumes.push(Volume {
                label,
                mount: d.mount_point().to_string_lossy().into_owned(),
                fs: d.file_system().to_string_lossy().into_owned(),
                total: d.total_space() as f64,
                available: d.available_space() as f64,
                removable: d.is_removable(),
                kind: format!("{}", d.kind()),
            });
        }
        if tick > 0 {
            self.total_read += read;
            self.total_written += written;
        }
        volumes.sort_by(|a, b| a.mount.cmp(&b.mount));
        #[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(unused_mut))]
        let mut disk = DiskSnap {
            volumes,
            read_rate: if tick > 0 { read / dt } else { 0.0 },
            write_rate: if tick > 0 { written / dt } else { 0.0 },
            total_read: self.total_read,
            total_written: self.total_written,
        };
        #[cfg(target_os = "macos")]
        if let Some((r, w, tr, tw)) = self.mac.disk.sample() {
            disk.read_rate = r;
            disk.write_rate = w;
            disk.total_read = tr;
            disk.total_written = tw;
        }
        #[cfg(target_os = "linux")]
        if let Some((r, w, tr, tw)) = self.lin.disk.sample() {
            disk.read_rate = r;
            disk.write_rate = w;
            disk.total_read = tr;
            disk.total_written = tw;
        }

        let mut net = NetSnap::default();
        #[cfg(target_os = "macos")]
        if tick.is_multiple_of(30) {
            self.mac.names = super::machw::interface_names();
        }
        #[cfg(target_os = "linux")]
        if tick.is_multiple_of(30) || self.nets.keys().any(|k| !self.lin.names.contains_key(&*k.to_string_lossy())) {
            self.lin.names = super::linhw::interface_names();
        }
        for (name, d) in &self.nets {
            let name = name.to_string_lossy().into_owned();
            if hidden_interface(&name) {
                continue;
            }
            #[cfg(not(any(target_os = "macos", target_os = "linux")))]
            let kind = IfaceKind::from_name(&name);
            #[cfg(target_os = "macos")]
            let (name, kind) = self.mac.names.get(&name).cloned().unwrap_or_else(|| super::machw::fallback_interface(&name));
            #[cfg(target_os = "linux")]
            let up = super::linhw::iface_up(&name).unwrap_or(matches!(d.operational_state(), InterfaceOperationalState::Up));
            #[cfg(not(target_os = "linux"))]
            let up = matches!(d.operational_state(), InterfaceOperationalState::Up) || d.total_received() > 0;
            #[cfg(target_os = "linux")]
            let (name, kind) = self.lin.names.get(&name).cloned().unwrap_or_else(|| super::linhw::classify(&name, false, true));
            let mut ipv4 = vec![];
            let mut ipv6 = vec![];
            for ip in d.ip_networks() {
                match ip.addr {
                    std::net::IpAddr::V4(a) => ipv4.push(a.to_string()),
                    std::net::IpAddr::V6(a) => ipv6.push(a.to_string()),
                }
            }
            let iface = Iface {
                name: name.clone(),
                kind,
                mac: d.mac_address().to_string(),
                ipv4,
                ipv6,
                up,
                link_speed: d.transmit_link_speed(),
                rx_rate: if tick > 0 { d.received() as f64 / dt } else { 0.0 },
                tx_rate: if tick > 0 { d.transmitted() as f64 / dt } else { 0.0 },
                total_rx: d.total_received() as f64,
                total_tx: d.total_transmitted() as f64,
            };
            if kind != IfaceKind::Loopback {
                net.rx_rate += iface.rx_rate;
                net.tx_rate += iface.tx_rate;
                net.total_rx += iface.total_rx;
                net.total_tx += iface.total_tx;
            }
            net.interfaces.push(iface);
        }
        net.interfaces.sort_by(|a, b| (b.total_rx + b.total_tx).total_cmp(&(a.total_rx + a.total_tx)));

        #[cfg(windows)]
        let conns = tick.is_multiple_of(3).then(|| self.win.tcp_connections());
        #[cfg(target_os = "linux")]
        let conns = tick.is_multiple_of(3).then(super::linhw::tcp_connections);
        #[cfg(not(any(windows, target_os = "linux")))]
        let conns = None;

        net.latency = self.latency.poll();
        #[cfg(windows)]
        let gpu = self.gpu.as_mut().map(|g| g.sample()).unwrap_or_default();
        #[cfg(target_os = "macos")]
        let gpu = super::machw::gpu();
        #[cfg(target_os = "linux")]
        let gpu = self.lin.gpu.sample();
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        let gpu = super::GpuSnap::default();
        #[cfg(windows)]
        let power = {
            let mut p = self.power.sample(tick);
            p.requests = self.wake.lock().clone();
            p
        };
        #[cfg(target_os = "macos")]
        let (power, sensors) = self.mac_power(tick);
        #[cfg(target_os = "linux")]
        let (power, sensors) = self.lin_power(tick);
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        let power = super::PowerSnap::default();
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        let sensors = SensorSnap::default();

        Sample { cpu, mem, disk, net, procs, sys, conns, gpu, power, sensors }
    }
}

#[cfg(windows)]
fn wake_poller() -> std::sync::Arc<parking_lot::Mutex<Option<Vec<super::WakeRequest>>>> {
    let slot = std::sync::Arc::new(parking_lot::Mutex::new(None));
    let s = slot.clone();
    std::thread::Builder::new()
        .name("komtr-wake".into())
        .spawn(move || {
            loop {
                *s.lock() = super::winhw::wake_requests();
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
        })
        .ok();
    slot
}

#[cfg(target_os = "macos")]
impl LiveSource {
    fn mac_power(&mut self, tick: u64) -> (PowerSnap, SensorSnap) {
        use super::machw;
        let m = &mut self.mac;
        if tick.is_multiple_of(3) || m.battery.is_none() {
            m.battery = Some(machw::battery());
            if let Some(s) = &m.sensors {
                let readings = s.sample();
                m.sensor_snap.cpu_temp = machw::processor_temp(&readings);
                m.sensor_snap.readings = readings;
            }
        }
        m.sensor_snap.thermal = machw::thermal();
        if tick.is_multiple_of(30) {
            m.mode = machw::energy_mode();
        }
        if let Some(e) = m.energy.as_mut().and_then(|r| r.sample()) {
            m.energy_last = Some(e);
        }
        let b = m.battery.as_ref();
        let e = m.energy_last.as_ref();
        let power = PowerSnap {
            battery: b.and_then(|b| b.battery.clone()),
            on_ac: b.is_none_or(|b| b.on_ac),
            saver: m.mode.1,
            mode: m.mode.0.clone(),
            requests: None,
            cpu_w: e.map(|e| e.cpu),
            gpu_w: e.map(|e| e.gpu),
            ane_w: e.map(|e| e.ane),
            dram_w: e.map(|e| e.dram),
            system_in: b.and_then(|b| b.system_in),
            adapter_w: b.and_then(|b| b.adapter_w),
        };
        (power, m.sensor_snap.clone())
    }
}

#[cfg(target_os = "linux")]
impl LiveSource {
    fn lin_power(&mut self, tick: u64) -> (PowerSnap, SensorSnap) {
        use super::linhw;
        let l = &mut self.lin;
        if tick.is_multiple_of(3) || l.supply.is_none() {
            l.supply = Some(linhw::power_supplies());
            let gpu_temp = l.gpu.temperature().map(|c| ("GPU".to_string(), c));
            let (readings, cpu_temp, thermal) = l.sensors.sample(gpu_temp);
            l.sensor_snap = SensorSnap { readings, cpu_temp, thermal };
        }
        if tick.is_multiple_of(30) {
            l.mode = linhw::energy_mode();
        }
        if let Some(e) = l.rapl.as_mut().and_then(|r| r.sample()) {
            l.energy_last = Some(e);
        }
        let (battery, on_ac) = l.supply.clone().unwrap_or((None, true));
        let e = l.energy_last.as_ref();
        let power = PowerSnap {
            battery,
            on_ac,
            saver: l.mode.1,
            mode: l.mode.0.clone(),
            requests: l.wake.lock().clone(),
            cpu_w: e.map(|e| e.cpu),
            gpu_w: e.and_then(|e| e.gpu),
            ane_w: None,
            dram_w: e.and_then(|e| e.dram),
            system_in: None,
            adapter_w: None,
        };
        (power, l.sensor_snap.clone())
    }
}
