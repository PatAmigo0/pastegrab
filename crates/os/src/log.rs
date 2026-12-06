//! Rotating diagnostic log under `<data>/logs/pastegrab.log`. Every line is scrubbed before
//! writing so proxy passwords and auth headers never land on disk.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use pastegrab_domain::network::redact_secrets;

const MAX_BYTES: u64 = 1024 * 1024;
const KEEP: usize = 3;

/// Thread-safe rotating log file.
#[derive(Debug, Clone)]
pub struct FileLog {
    path: PathBuf,
    lock: Arc<Mutex<()>>,
}

impl FileLog {
    /// Log stored at `dir/pastegrab.log`.
    #[must_use]
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            path: dir.join("pastegrab.log"),
            lock: Arc::new(Mutex::new(())),
        }
    }

    /// Appends one timestamped, credential-scrubbed entry.
    pub fn write(&self, message: &str) {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        rotate_if_needed(&self.path);
        let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        else {
            return;
        };
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let clean = redact_secrets(message);
        for line in clean.lines() {
            let _ = writeln!(file, "[{secs}] {line}");
        }
    }

    /// Returns up to the last `max_lines` lines from the active log file.
    #[must_use]
    pub fn recent(&self, max_lines: usize) -> String {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let Ok(text) = fs::read_to_string(&self.path) else {
            return String::new();
        };
        let lines: Vec<&str> = text.lines().collect();
        let start = lines.len().saturating_sub(max_lines);
        lines[start..].join("\n")
    }
}

fn rotate_if_needed(path: &Path) {
    let size = fs::metadata(path).map_or(0, |m| m.len());
    if size < MAX_BYTES {
        return;
    }
    for n in (1..KEEP).rev() {
        let from = rotated(path, n);
        let to = rotated(path, n + 1);
        let _ = fs::remove_file(&to);
        let _ = fs::rename(&from, &to);
    }
    let first = rotated(path, 1);
    let _ = fs::remove_file(&first);
    let _ = fs::rename(path, &first);
}

fn rotated(path: &Path, index: usize) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{index}"));
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use pastegrab_testkit::TempDir;

    use super::FileLog;

    #[test]
    fn writes_scrubbed_lines_and_reads_tail() {
        let dir = TempDir::new("file-log").expect("temp dir");
        let log = FileLog::in_dir(dir.path());
        log.write("proxy http://alice:pw@127.0.0.1:8080\nsecond line");
        log.write("third line");
        let tail = log.recent(2);
        assert!(!tail.contains("alice"));
        assert!(!tail.contains("pw"));
        assert!(tail.contains("second line"));
        assert!(tail.contains("third line"));
        let all = log.recent(10);
        assert!(all.contains("http://***@127.0.0.1:8080"));
    }
}
