//! Numbers as the pages show them.

/// A size in bytes: "48 KB", "1.25 MB", "30 MB".
pub fn bytes(n: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;
    let (unit, name) = if n >= GB {
        (GB, "GB")
    } else if n >= MB {
        (MB, "MB")
    } else if n >= KB {
        (KB, "KB")
    } else {
        return format!("{n} bytes");
    };
    let v = n as f64 / unit as f64;
    if n % unit == 0 {
        format!("{} {name}", n / unit)
    } else {
        let s = format!("{v:.2}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        format!("{s} {name}")
    }
}

/// A clock: "3.60 GHz" from 1000 MHz up, else "800 MHz".
pub fn mhz(m: f64) -> String {
    if m >= 1000.0 {
        format!("{:.2} GHz", m / 1000.0)
    } else {
        format!("{:.0} MHz", m)
    }
}

/// "yes" or "no".
pub fn yes(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

/// "1 core", "6 cores".
pub fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
