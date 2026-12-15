const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];

pub fn percent(v: f64) -> String {
    format!("{:.0}%", (v * 100.0).max(0.0))
}

pub fn percent1(v: f64) -> String {
    format!("{:.1}%", (v * 100.0).max(0.0))
}

pub fn bytes_parts(b: f64) -> (String, String) {
    let mut v = b.max(0.0);
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    let num = if i == 0 || v >= 100.0 {
        format!("{v:.0}")
    } else if v >= 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    };
    (num, UNITS[i].to_string())
}

pub fn bytes(b: f64) -> String {
    let (n, u) = bytes_parts(b);
    format!("{n} {u}")
}

pub fn rate_parts(bps: f64) -> (String, String) {
    let (n, u) = bytes_parts(bps);
    (n, format!("{u}/s"))
}

pub fn rate(bps: f64) -> String {
    let (n, u) = rate_parts(bps);
    format!("{n} {u}")
}

static NET_BITS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_net_bits(on: bool) {
    NET_BITS.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn net_rate_parts(bps: f64) -> (String, String) {
    if !NET_BITS.load(std::sync::atomic::Ordering::Relaxed) {
        return rate_parts(bps);
    }
    let bits = bps * 8.0;
    let units = ["bit/s", "Kbit/s", "Mbit/s", "Gbit/s"];
    let mut v = bits;
    let mut i = 0;
    while v >= 1000.0 && i < units.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    let n = if i == 0 || v >= 100.0 {
        format!("{v:.0}")
    } else if v >= 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    };
    (n, units[i].to_string())
}

pub fn net_rate(bps: f64) -> String {
    let (n, u) = net_rate_parts(bps);
    format!("{n} {u}")
}

pub fn compact(b: f64) -> String {
    let (n, u) = bytes_parts(b);
    format!("{n}{}", &u[..1])
}

pub fn gb(b: f64, decimals: usize) -> String {
    format!("{:.*}", decimals, b / 1024f64.powi(3))
}

pub fn number(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn duration(secs: f64) -> String {
    let total = (secs.max(0.0) / 60.0) as u64;
    let (d, h, m) = (total / 1440, (total % 1440) / 60, total % 60);
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}m")
    }
}

pub fn uptime_long(secs: f64) -> String {
    let total = (secs.max(0.0) / 60.0) as u64;
    let (d, h, m) = (total / 1440, (total % 1440) / 60, total % 60);
    let mut parts = vec![];
    if d > 0 {
        parts.push(format!("{d} {}", if d == 1 { "day" } else { "days" }));
    }
    if h > 0 {
        parts.push(format!("{h} {}", if h == 1 { "hr" } else { "hrs" }));
    }
    parts.push(format!("{m} min"));
    parts.join(", ")
}

pub fn link_speed(bps: u64) -> String {
    if bps >= 1_000_000_000 { format!("{:.1} Gbps", bps as f64 / 1e9) } else { format!("{:.0} Mbps", bps as f64 / 1e6) }
}

pub fn time_axis(seconds: f64) -> Vec<String> {
    (0..=4)
        .map(|i| {
            let s = seconds * (4 - i) as f64 / 4.0;
            if s == 0.0 {
                "now".into()
            } else if s >= 60.0 {
                format!("-{:.0}m", s / 60.0)
            } else {
                format!("-{s:.0}s")
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bytes_like_explorer() {
        assert_eq!(bytes(512.0), "512 B");
        assert_eq!(bytes(1536.0), "1.50 KB");
        assert_eq!(bytes(412.6 * 1024f64.powi(3)), "413 GB");
        assert_eq!(rate(2.5 * 1024.0 * 1024.0), "2.50 MB/s");
    }

    #[test]
    fn groups_thousands() {
        assert_eq!(number(98412), "98,412");
        assert_eq!(number(7), "7");
    }

    #[test]
    fn short_durations() {
        assert_eq!(duration(3.0 * 86400.0 + 5.0 * 3600.0), "3d 5h");
        assert_eq!(uptime_long(8.0 * 3600.0 + 53.0 * 60.0), "8 hrs, 53 min");
    }
}
