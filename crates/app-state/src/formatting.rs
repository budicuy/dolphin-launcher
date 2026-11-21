//! Canonical byte, throughput, and time formatting utilities for HyperX Gaming Launcher.

/// Binary scale unit constants (1024 base).
pub const KB_BYTES: f64 = 1024.0;
pub const MB_BYTES: f64 = 1024.0 * 1024.0;
pub const GB_BYTES: f64 = 1024.0 * 1024.0 * 1024.0;

/// Scales raw byte quantity to appropriate unit and returns `(scaled_value, unit_suffix)`.
pub fn scale_bytes(bytes: u64) -> (f64, &'static str) {
    let bytes_f = bytes as f64;
    if bytes_f < KB_BYTES {
        (bytes_f, "B")
    } else if bytes_f < MB_BYTES {
        (bytes_f / KB_BYTES, "KB")
    } else if bytes_f < GB_BYTES {
        (bytes_f / MB_BYTES, "MB")
    } else {
        (bytes_f / GB_BYTES, "GB")
    }
}

/// Formats byte quantities into human-readable string with 2 decimal places (or integer for B).
pub fn format_bytes(bytes: u64) -> String {
    let (scaled, unit) = scale_bytes(bytes);
    if unit == "B" {
        format!("{bytes} B")
    } else {
        format!("{scaled:.2} {unit}")
    }
}

/// Compact format for byte quantities with 1 decimal place (or integer for B).
pub fn format_bytes_compact(bytes: u64) -> String {
    let (scaled, unit) = scale_bytes(bytes);
    if unit == "B" {
        format!("{bytes} B")
    } else {
        format!("{scaled:.1} {unit}")
    }
}

/// Formats byte quantities strictly in GB with 1 decimal place (e.g. "62.0 GB").
pub fn format_gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / GB_BYTES)
}

/// Formats bandwidth or disk throughput into human-readable rate string (e.g. "12.00 MB/s").
pub fn format_speed(bytes_per_sec: u64) -> String {
    format!("{}/s", format_bytes(bytes_per_sec))
}

/// Formats bandwidth throughput (canonical alias matching `home_overlays` convention).
pub fn format_speed_bps(bytes_per_sec: u64) -> String {
    format_speed(bytes_per_sec)
}

/// Formats estimated time to completion from remaining bytes and current throughput.
pub fn format_eta(bytes_remaining: u64, speed_bps: u64) -> String {
    if bytes_remaining == 0 {
        return "Complete".into();
    }
    if speed_bps == 0 {
        return "--".into();
    }
    let secs = bytes_remaining / speed_bps;
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {}s", secs / 60, secs % 60)
    } else {
        format!("{}h {}m", secs / 3600, (secs % 3600) / 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_canonical_byte_and_speed_scaling() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1024), "1.00 KB");
        assert_eq!(format_bytes(1024 * 1024), "1.00 MB");
        assert_eq!(format_bytes(1024 * 1024 * 5 + 512 * 1024), "5.50 MB");
        assert_eq!(format_bytes(1024 * 1024 * 1024), "1.00 GB");
        assert_eq!(format_bytes(1024 * 1024 * 1024 * 2), "2.00 GB");

        assert_eq!(format_bytes_compact(0), "0 B");
        assert_eq!(format_bytes_compact(1024), "1.0 KB");
        assert_eq!(format_bytes_compact(1024 * 1024), "1.0 MB");

        assert_eq!(format_gb(62 * 1024 * 1024 * 1024), "62.0 GB");

        assert_eq!(format_speed(0), "0 B/s");
        assert_eq!(format_speed(1024 * 500), "500.00 KB/s");
        assert_eq!(format_speed(12 * 1024 * 1024), "12.00 MB/s");
        assert_eq!(format_speed_bps(85_000_000), "81.06 MB/s");
        assert_eq!(format_speed_bps(0), "0 B/s");

        assert_eq!(format_eta(0, 100), "Complete");
        assert_eq!(format_eta(1000, 0), "--");
        assert_eq!(format_eta(45, 1), "45s");
        assert_eq!(format_eta(125, 1), "2m 5s");
        assert_eq!(format_eta(3665, 1), "1h 1m");
    }
}
