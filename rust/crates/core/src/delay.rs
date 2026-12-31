//! `sleep "$delay"` without a process for the plain decimals tmux options
//! and settings use. Anything else still goes to `sleep` itself, so its
//! suffixes, error text and status stay the same.

use std::{
    ffi::OsStr,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

/// Plain decimal seconds (`2`, `0.5`, `.1`); `None` for anything else.
pub fn seconds(delay: &OsStr) -> Option<Duration> {
    let text = delay.to_str()?;
    let plain = text.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && text.bytes().filter(|&b| b == b'.').count() <= 1
        && text.bytes().any(|b| b.is_ascii_digit());
    plain
        .then(|| text.parse::<f64>().ok())
        .flatten()
        .and_then(|s| Duration::try_from_secs_f64(s).ok())
}

/// `sleep "$delay"`: true when it slept.
pub fn sleep(delay: impl AsRef<OsStr>) -> bool {
    let delay = delay.as_ref();
    if let Some(pause) = seconds(delay) {
        thread::sleep(pause);
        return true;
    }
    let status = Command::new("sleep")
        .arg(delay)
        .stdin(Stdio::null())
        .status();
    status.is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn os(s: &str) -> &OsStr {
        OsStr::new(s)
    }

    #[test]
    fn seconds_reads_plain_decimals_only() {
        assert_eq!(seconds(os("0.5")), Some(Duration::from_millis(500)));
        assert_eq!(seconds(os(".1")), Some(Duration::from_millis(100)));
        assert_eq!(seconds(os("2")), Some(Duration::from_secs(2)));
        for odd in ["", ".", "1.2.3", "1s", "-1", "inf", "1e2"] {
            assert_eq!(seconds(os(odd)), None, "{odd}");
        }
    }

    #[test]
    fn plain_delays_sleep_in_process_and_odd_ones_keep_sleeps_status() {
        let start = Instant::now();
        assert!(sleep("0.05"));
        assert!(start.elapsed() >= Duration::from_millis(50));
        assert!(sleep("0"));
        assert!(!sleep("not-a-delay"));
    }
}
