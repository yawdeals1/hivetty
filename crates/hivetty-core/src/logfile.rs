//! Log and crash files in `<data>\logs`. Release builds have no console, so this is where errors
//! go. Lines are redacted before they are written.

use crate::redact::redact;
use parking_lot::Mutex;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX: u64 = 2 * 1024 * 1024;
const KEEP_CRASHES: usize = 10;

struct Log {
    dir: PathBuf,
    name: &'static str,
}

static LOG: Mutex<Option<Log>> = Mutex::new(None);

/// UTC time as `2026-01-31 12:34:56.789`.
pub fn stamp(t: SystemTime) -> String {
    let d = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    let (secs, ms) = (d.as_secs() as i64, d.subsec_millis());
    // days -> civil date (Howard Hinnant's algorithm)
    let z = secs / 86400 + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + i64::from(month <= 2);
    let s = secs % 86400;
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}.{ms:03}", s / 3600, s / 60 % 60, s % 60)
}

/// Start logging to `<dir>\<name>.log`, and write a crash file when a thread panics.
pub fn init(dir: &Path, name: &'static str) {
    let _ = std::fs::create_dir_all(dir);
    *LOG.lock() = Some(Log { dir: dir.to_path_buf(), name });
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        crash(&format!("thread '{}' {info}\n\n{}", thread.name().unwrap_or("?"), std::backtrace::Backtrace::force_capture()));
        prev(info);
    }));
}

/// Append a line. Does nothing before [`init`]. Never panics.
pub fn write(line: &str) {
    // try for a moment only: a crash while this lock is held must not hang
    let Some(guard) = LOG.try_lock_for(std::time::Duration::from_millis(500)) else { return };
    let Some(l) = guard.as_ref() else { return };
    let path = l.dir.join(format!("{}.log", l.name));
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX) {
        let _ = std::fs::rename(&path, l.dir.join(format!("{}.old.log", l.name)));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(format!("{} {}\n", stamp(SystemTime::now()), redact(line)).as_bytes());
    }
}

/// Record a crash: a line in the log and a file of its own.
pub fn crash(text: &str) {
    write(&format!("CRASH {}", text.lines().take(3).collect::<Vec<_>>().join(" ")));
    let Some(guard) = LOG.try_lock_for(std::time::Duration::from_millis(500)) else { return };
    let Some(l) = guard.as_ref() else { return };
    let now = stamp(SystemTime::now());
    let file = format!("crash-{}-{}.txt", l.name, now.replace([' ', ':', '.'], "-"));
    let _ = std::fs::write(l.dir.join(file), format!("{} {} at {now} UTC\n\n{}\n", l.name, env!("CARGO_PKG_VERSION"), redact(text)));
    let old = crashes(&l.dir);
    for p in old.iter().rev().skip(KEEP_CRASHES) {
        let _ = std::fs::remove_file(p);
    }
}

/// Crash files in `dir`, oldest first.
pub fn crashes(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("crash-"))).collect();
    v.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH));
    v
}

/// Last `lines` lines of a log file.
pub fn tail(path: &Path, lines: usize) -> String {
    let text = std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

/// Print to stderr (visible in development) and to the log file.
#[macro_export]
macro_rules! logln {
    ($($t:tt)*) => {{
        let line = format!($($t)*);
        eprintln!("{line}");
        $crate::logfile::write(&line);
    }};
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn stamps() {
        assert_eq!(stamp(UNIX_EPOCH), "1970-01-01 00:00:00.000");
        assert_eq!(stamp(UNIX_EPOCH + Duration::from_millis(1_709_210_096_789)), "2024-02-29 12:34:56.789");
        assert_eq!(stamp(UNIX_EPOCH + Duration::from_secs(1_798_761_599)), "2026-12-31 23:59:59.000");
    }

    #[test]
    fn logs_are_redacted_and_panics_leave_a_file() {
        let dir = std::env::temp_dir().join(format!("hivetty-log-{}", Uuid::new_v4()));
        init(&dir, "test");
        crate::logln!("failed with GITHUB_TOKEN={}", "abc123");
        let _ = std::thread::Builder::new().name("boom".into()).spawn(|| panic!("went wrong: password=hunter2")).unwrap().join();
        let log = tail(&dir.join("test.log"), 50);
        assert!(log.contains("failed with GITHUB_TOKEN=") && !log.contains("abc123"), "{log}");
        let files = crashes(&dir);
        assert_eq!(files.len(), 1);
        let text = std::fs::read_to_string(&files[0]).unwrap();
        assert!(text.contains("thread 'boom'") && text.contains("went wrong") && !text.contains("hunter2"), "{text}");
        *LOG.lock() = None;
        let _ = std::fs::remove_dir_all(&dir);
    }

    use uuid::Uuid;
}
