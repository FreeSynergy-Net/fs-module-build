//! The real reading of the machine (Linux): `/proc` and the free space of a volume.
//!
//! Pattern: Strategy (the real implementation of [`crate::guard::Reading`]). Another system answers `None` for every reading, which the guard
//! treats as the worst case (the queue stays at the floor) until that system has a reading of its own.

use std::path::Path;

use crate::guard::Reading;

/// Reads the machine this process runs on.
#[derive(Clone, Copy, Debug, Default)]
pub struct Procfs;

/// The `MemAvailable` line of a `/proc/meminfo` text, in gigabytes.
fn ram_gb(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find(|l| l.starts_with("MemAvailable:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1_048_576)
}

/// The third field (15 minutes) of a `/proc/loadavg` text.
fn load15_of(loadavg: &str) -> Option<f64> {
    loadavg.split_whitespace().nth(2)?.parse().ok()
}

impl Reading for Procfs {
    fn available_ram_gb(&self) -> Option<u64> {
        ram_gb(&std::fs::read_to_string("/proc/meminfo").ok()?)
    }

    fn load15(&self) -> Option<f64> {
        load15_of(&std::fs::read_to_string("/proc/loadavg").ok()?)
    }

    fn free_disk_gb(&self, path: &Path) -> Option<u64> {
        Some(fs4::available_space(path).ok()? / 1_073_741_824)
    }

    fn process_running(&self, name: &str) -> Option<bool> {
        let dir = std::fs::read_dir("/proc").ok()?;
        for entry in dir.flatten() {
            let file = entry.file_name();
            if !file.to_string_lossy().bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let named = std::fs::read_to_string(entry.path().join("comm"))
                .is_ok_and(|comm| comm.trim_end() == name);
            if named {
                return Some(true);
            }
        }
        Some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_meminfo_and_loadavg_texts_are_read() {
        assert_eq!(
            ram_gb("MemTotal: 1 kB\nMemAvailable:   67108864 kB\n"),
            Some(64)
        );
        assert_eq!(ram_gb("MemTotal: 1 kB\n"), None);
        assert_eq!(load15_of("0.50 1.00 2.50 1/100 123\n"), Some(2.5));
        assert_eq!(load15_of(""), None);
    }
}
