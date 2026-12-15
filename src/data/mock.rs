use super::*;

const GB: f64 = 1024.0 * 1024.0 * 1024.0;
const MB: f64 = 1024.0 * 1024.0;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % 10_000) as f64 / 10_000.0
    }
}

struct MockProc {
    pid: u32,
    parent: u32,
    name: &'static str,
    exe: &'static str,
    user: &'static str,
    cpu: f64,
    mem: f64,
    threads: u32,
    io: f64,
}

pub struct MockSource {
    t: f64,
    rng: Rng,
    procs: Vec<MockProc>,
    total_read: f64,
    total_written: f64,
    total_rx: f64,
    total_tx: f64,
}

impl MockSource {
    pub fn new() -> Self {
        let mut procs = vec![];
        let mut pid = 4u32;
        let mut add =
            |name: &'static str, exe: &'static str, user: &'static str, cpu: f64, mem_mb: f64, threads: u32, io: f64, n: usize| {
                for i in 0..n {
                    pid += 4 + (i as u32 % 3) * 8;
                    procs.push(MockProc { pid, parent: 4, name, exe, user, cpu: cpu / n as f64, mem: mem_mb * MB / n as f64, threads, io });
                }
            };
        let sys = "SYSTEM";
        let me = "komtr";
        add("System", "", sys, 0.012, 4.0, 280, 0.4, 1);
        add("Registry", "", sys, 0.0, 62.0, 4, 0.0, 1);
        add("smss.exe", r"C:\Windows\System32\smss.exe", sys, 0.0, 1.2, 2, 0.0, 1);
        add("csrss.exe", r"C:\Windows\System32\csrss.exe", sys, 0.002, 6.0, 14, 0.0, 2);
        add("wininit.exe", r"C:\Windows\System32\wininit.exe", sys, 0.0, 7.0, 3, 0.0, 1);
        add("services.exe", r"C:\Windows\System32\services.exe", sys, 0.001, 11.0, 9, 0.0, 1);
        add("lsass.exe", r"C:\Windows\System32\lsass.exe", sys, 0.002, 24.0, 11, 0.0, 1);
        add("svchost.exe", r"C:\Windows\System32\svchost.exe", sys, 0.03, 980.0, 12, 0.6, 38);
        add("dwm.exe", r"C:\Windows\System32\dwm.exe", "DWM-1", 0.035, 160.0, 22, 0.0, 1);
        add("explorer.exe", r"C:\Windows\explorer.exe", me, 0.012, 210.0, 96, 0.2, 1);
        add("MsMpEng.exe", r"C:\ProgramData\Microsoft\Windows Defender\Platform\MsMpEng.exe", sys, 0.02, 240.0, 40, 3.0, 1);
        add("SearchHost.exe", r"C:\Windows\SystemApps\SearchHost.exe", me, 0.001, 120.0, 40, 0.0, 1);
        add("StartMenuExperienceHost.exe", r"C:\Windows\SystemApps\StartMenuExperienceHost.exe", me, 0.0, 70.0, 20, 0.0, 1);
        add("RuntimeBroker.exe", r"C:\Windows\System32\RuntimeBroker.exe", me, 0.001, 60.0, 8, 0.0, 5);
        add("msedge.exe", r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe", me, 0.06, 1450.0, 22, 0.8, 12);
        add("Code.exe", r"C:\Users\komtr\AppData\Local\Programs\Microsoft VS Code\Code.exe", me, 0.045, 1150.0, 30, 0.5, 9);
        add("Teams.exe", r"C:\Program Files\WindowsApps\MSTeams\ms-teams.exe", me, 0.025, 780.0, 50, 0.1, 4);
        add("WindowsTerminal.exe", r"C:\Program Files\WindowsApps\WindowsTerminal.exe", me, 0.004, 95.0, 24, 0.0, 1);
        add("cargo.exe", r"C:\Users\komtr\.cargo\bin\cargo.exe", me, 0.09, 380.0, 18, 6.0, 1);
        add("rust-analyzer.exe", r"C:\Users\komtr\.vscode\extensions\rust-analyzer.exe", me, 0.03, 1700.0, 26, 0.4, 1);
        add("OneDrive.exe", r"C:\Program Files\Microsoft OneDrive\OneDrive.exe", me, 0.003, 110.0, 30, 1.2, 1);
        add("Spotify.exe", r"C:\Users\komtr\AppData\Roaming\Spotify\Spotify.exe", me, 0.012, 420.0, 40, 0.1, 5);
        add("vmmem", "", sys, 0.02, 2100.0, 16, 0.4, 1);
        add("KomtrZ.exe", r"C:\Program Files\KomtrZ\KomtrZ.exe", me, 0.004, 48.0, 14, 0.0, 1);
        add("audiodg.exe", r"C:\Windows\System32\audiodg.exe", "LOCAL SERVICE", 0.004, 14.0, 6, 0.0, 1);
        add("spoolsv.exe", r"C:\Windows\System32\spoolsv.exe", sys, 0.0, 12.0, 10, 0.0, 1);
        Self { t: 0.0, rng: Rng(0x2545F4914F6CDD1D), procs, total_read: 0.0, total_written: 0.0, total_rx: 0.0, total_tx: 0.0 }
    }

    fn wave(&mut self, period: f64, phase: f64) -> f64 {
        0.5 + 0.5 * ((self.t / period + phase) * std::f64::consts::TAU).sin()
    }

    fn burst(&mut self, chance: f64) -> f64 {
        if self.rng.next() < chance { 1.0 + self.rng.next() * 4.0 } else { 0.0 }
    }
}

impl Source for MockSource {
    fn name(&self) -> &'static str {
        "Mock"
    }

    fn machine(&mut self) -> MachineInfo {
        MachineInfo {
            host: "KOMTR-STUDIO".into(),
            manufacturer: "Contoso".into(),
            model: "Studio Laptop 14".into(),
            family: "Studio".into(),
            form: match std::env::var("KOMTR_FORM").as_deref() {
                Ok("desktop") => FormFactor::Desktop,
                Ok("aio") => FormFactor::AllInOne,
                Ok("tower") => FormFactor::Tower,
                Ok("mini") => FormFactor::Mini,
                Ok("tablet") => FormFactor::Tablet,
                _ => FormFactor::Laptop,
            },
            os: "Windows 11 Pro 24H2".into(),
            os_build: "26100.2605".into(),
            cpu_brand: "Contoso Core 12-Thread @ 3.6 GHz".into(),
            cores_physical: 8,
            cores_logical: 12,
            memory: 32.0 * GB,
            displays: vec![
                Display { name: "Built-in display".into(), resolution: "2880 x 1800".into(), refresh: "120 Hz".into(), main: true },
                Display { name: "DELL U2723QE".into(), resolution: "3840 x 2160".into(), refresh: "60 Hz".into(), main: false },
            ],
            photo: None,
            photo_source: String::new(),
        }
    }

    fn sample(&mut self, dt: f64, _tick: u64) -> Sample {
        self.t += dt;
        let base = 0.16 + 0.2 * self.wave(41.0, 0.0) + 0.08 * self.wave(7.0, 0.3);
        let spike = self.burst(0.08) * 0.06;
        let total = (base + spike + self.rng.next() * 0.04).clamp(0.02, 0.98);
        let kernel = total * (0.22 + 0.1 * self.rng.next());
        let per_core: Vec<f64> = (0..12)
            .map(|i| {
                let bias = if i < 8 { 1.15 } else { 0.6 };
                (total * bias * (0.55 + self.rng.next() * 0.9)).clamp(0.0, 1.0)
            })
            .collect();
        let cpu = CpuSnap { total, user: total - kernel, kernel, per_core, freq_mhz: 3600, ..Default::default() };

        let total_mem = 32.0 * GB;
        let in_use = (17.5 + 1.6 * self.wave(60.0, 0.1) + self.rng.next() * 0.2) * GB;
        let modified = (0.35 + 0.1 * self.rng.next()) * GB;
        let standby = 9.8 * GB - 0.5 * self.wave(60.0, 0.1) * GB;
        let free = (total_mem - in_use - modified - standby).max(0.2 * GB);
        let mem = MemSnap {
            total: total_mem,
            available: standby + free,
            in_use,
            modified,
            standby,
            free,
            commit_used: in_use + 6.4 * GB,
            commit_limit: 38.0 * GB,
            paged_pool: 0.9 * GB,
            nonpaged_pool: 0.42 * GB,
            swap_total: 6.0 * GB,
            swap_used: 0.8 * GB,
            mac: None,
        };

        let read_rate = (0.4 + self.burst(0.25) * 18.0 + self.rng.next()) * MB;
        let write_rate = (0.3 + self.burst(0.2) * 9.0 + self.rng.next() * 0.6) * MB;
        self.total_read += read_rate * dt;
        self.total_written += write_rate * dt;
        let disk = DiskSnap {
            volumes: vec![
                Volume {
                    label: "Windows".into(),
                    mount: "C:\\".into(),
                    fs: "NTFS".into(),
                    total: 952.0 * GB,
                    available: 412.6 * GB,
                    removable: false,
                    kind: "SSD".into(),
                },
                Volume {
                    label: "Data".into(),
                    mount: "D:\\".into(),
                    fs: "NTFS".into(),
                    total: 1863.0 * GB,
                    available: 1104.0 * GB,
                    removable: false,
                    kind: "HDD".into(),
                },
                Volume {
                    label: "USB".into(),
                    mount: "E:\\".into(),
                    fs: "exFAT".into(),
                    total: 58.6 * GB,
                    available: 21.3 * GB,
                    removable: true,
                    kind: "Unknown".into(),
                },
            ],
            read_rate,
            write_rate,
            total_read: self.total_read,
            total_written: self.total_written,
        };

        let rx = (0.15 + self.burst(0.3) * 2.2 + 0.6 * self.wave(23.0, 0.5)) * MB;
        let tx = (0.04 + self.burst(0.15) * 0.5 + self.rng.next() * 0.05) * MB;
        self.total_rx += rx * dt;
        self.total_tx += tx * dt;
        let net = NetSnap {
            interfaces: vec![
                Iface {
                    name: "Wi-Fi".into(),
                    kind: IfaceKind::WiFi,
                    mac: "3C:22:FB:10:4A:7E".into(),
                    ipv4: vec!["192.168.1.24".into()],
                    ipv6: vec!["fe80::1c4f:9a2b:7e10:33a1".into()],
                    up: true,
                    link_speed: Some(1_201_000_000),
                    rx_rate: rx,
                    tx_rate: tx,
                    total_rx: self.total_rx + 18.2 * GB,
                    total_tx: self.total_tx + 2.4 * GB,
                },
                Iface {
                    name: "Ethernet".into(),
                    kind: IfaceKind::Ethernet,
                    mac: "00:E0:4C:68:01:9B".into(),
                    ipv4: vec![],
                    ipv6: vec![],
                    up: false,
                    link_speed: None,
                    rx_rate: 0.0,
                    tx_rate: 0.0,
                    total_rx: 0.0,
                    total_tx: 0.0,
                },
                Iface {
                    name: "vEthernet (WSL)".into(),
                    kind: IfaceKind::Virtual,
                    mac: "00:15:5D:7A:21:04".into(),
                    ipv4: vec!["172.24.112.1".into()],
                    ipv6: vec![],
                    up: true,
                    link_speed: Some(10_000_000_000),
                    rx_rate: 1200.0,
                    tx_rate: 800.0,
                    total_rx: 140.0 * MB,
                    total_tx: 96.0 * MB,
                },
            ],
            rx_rate: rx,
            tx_rate: tx,
            latency: None,
            total_rx: self.total_rx + 18.2 * GB,
            total_tx: self.total_tx + 2.4 * GB,
        };

        let mut procs = Vec::with_capacity(self.procs.len());
        let mut threads = 0u64;
        for i in 0..self.procs.len() {
            let jitter = 0.4 + self.rng.next() * 1.4;
            let io_burst = self.burst(0.2);
            let p = &self.procs[i];
            let cpu = (p.cpu * jitter * (total / 0.3)).clamp(0.0, 1.0);
            threads += p.threads as u64;
            procs.push(Proc {
                pid: p.pid,
                parent: Some(p.parent),
                name: p.name.into(),
                exe: p.exe.into(),
                user: p.user.into(),
                mine: p.user == "komtr",
                cpu,
                memory: p.mem * (0.97 + 0.06 * jitter / 1.8),
                threads: Some(p.threads),
                read_rate: p.io * io_burst * 0.4 * MB,
                write_rate: p.io * io_burst * 0.2 * MB,
                started: 1_734_000_000 + p.pid as u64,
                bundle: None,
                watts: None,
            });
        }

        let sys = SysSnap {
            uptime: 3.0 * 86400.0 + 5.0 * 3600.0 + 1260.0 + self.t,
            process_count: procs.len(),
            thread_count: Some(threads),
            handle_count: Some(98_412),
            queue_length: Some((total * 4.0 * self.rng.next()).floor()),
            load_avg: None,
        };

        let conns = vec![
            Conn { local: "192.168.1.24:51544".into(), remote: "13.107.42.14:443".into(), state: "ESTABLISHED", pid: procs[56].pid },
            Conn { local: "192.168.1.24:51602".into(), remote: "140.82.112.25:443".into(), state: "ESTABLISHED", pid: procs[68].pid },
            Conn { local: "192.168.1.24:51618".into(), remote: "35.186.224.25:443".into(), state: "ESTABLISHED", pid: procs[85].pid },
            Conn { local: "192.168.1.24:51700".into(), remote: "52.112.95.3:443".into(), state: "TIME WAIT", pid: 0 },
            Conn { local: "0.0.0.0:135".into(), remote: "*".into(), state: "LISTEN", pid: procs[10].pid },
            Conn { local: "0.0.0.0:445".into(), remote: "*".into(), state: "LISTEN", pid: 4 },
            Conn { local: "127.0.0.1:9229".into(), remote: "*".into(), state: "LISTEN", pid: procs[77].pid },
        ];

        let g3d = (0.18 + 0.22 * self.wave(17.0, 0.0) + self.burst(0.2) * 0.35).clamp(0.0, 1.0);
        let decode = (0.06 + 0.05 * self.wave(9.0, 1.0)).clamp(0.0, 1.0);
        let gpu = GpuSnap {
            available: true,
            name: "NVIDIA GeForce RTX 4060 Laptop GPU".into(),
            vram: 8.0 * GB,
            device: g3d.max(decode),
            three_d: g3d,
            copy: (0.03 + self.rng.next() * 0.04).clamp(0.0, 1.0),
            video_decode: decode,
            video_encode: 0.0,
            compute: (0.02 + self.burst(0.1) * 0.2).clamp(0.0, 1.0),
            dedicated_used: (2.1 + 0.4 * self.wave(31.0, 0.3)) * GB,
            shared_used: 0.62 * GB,
            ..Default::default()
        };
        let rate = 13.5 + 4.0 * self.wave(19.0, 0.7) + self.burst(0.2) * 9.0;
        let power = PowerSnap {
            battery: Some(Battery {
                percent: 0.78,
                charging: false,
                on_ac: false,
                time_remaining: Some(4.0 * 3600.0 + 12.0 * 60.0),
                design_mwh: Some(70_000.0),
                full_mwh: Some(64_400.0),
                cycles: Some(214),
                temperature: Some(31.5),
                rate_w: Some(-rate),
            }),
            on_ac: false,
            saver: false,
            mode: "Balanced".into(),
            requests: Some(vec![
                WakeRequest {
                    process: "msedge.exe".into(),
                    exe: r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe".into(),
                    reason: "Video Wake Lock".into(),
                    display: true,
                },
                WakeRequest {
                    process: "Spotify.exe".into(),
                    exe: r"C:\Users\lit\AppData\Roaming\Spotify\Spotify.exe".into(),
                    reason: "Playing audio".into(),
                    display: false,
                },
                WakeRequest {
                    process: "Legacy Kernel Caller".into(),
                    exe: String::new(),
                    reason: "An audio stream is currently in use.".into(),
                    display: false,
                },
            ]),
            ..Default::default()
        };
        let mut net = net;
        net.latency = Some(17.0 + 6.0 * self.wave(13.0, 0.2) + self.rng.next() * 3.0);

        Sample { cpu, mem, disk, net, procs, sys, conns: Some(conns), gpu, power, sensors: SensorSnap::default() }
    }
}
