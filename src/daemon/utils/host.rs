//! Daemon hostname resolution.

use std::sync::OnceLock;

/// Return the hostname of the machine running the daemon.
///
/// The hostname is read once per process and cached: a host rename while the
/// daemon runs is picked up at its next restart.
pub fn daemon_hostname() -> String {
    cached_hostname(&DAEMON_HOSTNAME, read_hostname)
}

static DAEMON_HOSTNAME: OnceLock<String> = OnceLock::new();

fn read_hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "unknown".to_string())
}

fn cached_hostname(cell: &OnceLock<String>, read: impl FnOnce() -> String) -> String {
    cell.get_or_init(read).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_hostname_reads_once() {
        use std::cell::Cell;
        let cell = OnceLock::new();
        let count = Cell::new(0);
        let first = cached_hostname(&cell, || {
            count.set(count.get() + 1);
            "h".to_string()
        });
        let second = cached_hostname(&cell, || {
            count.set(count.get() + 1);
            "h".to_string()
        });
        assert_eq!(first, "h", "first call should return the read value");
        assert_eq!(second, "h", "second call should return the cached value");
        assert_eq!(count.get(), 1, "the read closure should run exactly once");
    }
}
