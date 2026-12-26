use serde::Serialize;
use std::time::Instant;

#[derive(Clone, Debug, Serialize)]
pub struct RuntimeStats {
    pub rss_bytes: Option<u64>,
    pub cpu_seconds: Option<f64>,
    pub uptime_seconds: u64,
}

pub fn snapshot(started: Instant) -> RuntimeStats {
    RuntimeStats {
        rss_bytes: resident_bytes(),
        cpu_seconds: cpu_seconds(),
        uptime_seconds: started.elapsed().as_secs(),
    }
}

#[cfg(target_os = "linux")]
fn resident_bytes() -> Option<u64> {
    let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
    let resident_pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
    Some(resident_pages.saturating_mul(4096))
}

#[cfg(not(target_os = "linux"))]
fn resident_bytes() -> Option<u64> {
    None
}

#[cfg(target_os = "linux")]
fn cpu_seconds() -> Option<f64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let after_name = stat.rsplit_once(')')?.1;
    let fields: Vec<&str> = after_name.split_whitespace().collect();
    let utime: u64 = fields.get(11)?.parse().ok()?;
    let stime: u64 = fields.get(12)?.parse().ok()?;
    Some((utime + stime) as f64 / 100.0)
}

#[cfg(not(target_os = "linux"))]
fn cpu_seconds() -> Option<f64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_reports_uptime_and_never_panics() {
        let stats = snapshot(Instant::now());
        assert_eq!(stats.uptime_seconds, 0);
        #[cfg(target_os = "linux")]
        {
            assert!(stats.rss_bytes.unwrap_or(0) > 0);
            assert!(stats.cpu_seconds.is_some());
        }
    }
}
