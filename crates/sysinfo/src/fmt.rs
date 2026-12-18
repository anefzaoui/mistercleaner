//! Numbers as the pages show them.

/// A size in bytes: "48 KB", "1.25 MB", "30 MB".
pub fn bytes(n: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;
    const TB: u64 = GB * 1024;
    let (unit, name) = if n >= TB {
        (TB, "TB")
    } else if n >= GB {
        (GB, "GB")
    } else if n >= MB {
        (MB, "MB")
    } else if n >= KB {
        (KB, "KB")
    } else {
        return format!("{n} bytes");
    };
    let v = n as f64 / unit as f64;
    if n.is_multiple_of(unit) {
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

/// A list of numbers with runs shortened: "0-3, 8, 10-11".
pub fn ranges(mut v: Vec<u32>) -> String {
    v.sort_unstable();
    v.dedup();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < v.len() {
        let mut j = i;
        while j + 1 < v.len() && v[j].checked_add(1) == Some(v[j + 1]) {
            j += 1;
        }
        out.push(match j - i {
            0 => v[i].to_string(),
            1 => format!("{}, {}", v[i], v[j]),
            _ => format!("{}-{}", v[i], v[j]),
        });
        i = j + 1;
    }
    out.join(", ")
}
