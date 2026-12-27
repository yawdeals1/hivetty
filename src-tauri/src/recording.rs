//! Session recording: a pane's output written to an asciicast v2 file (`.cast`), the format
//! asciinema and its web player read. Recording happens where output arrives (the pane's
//! [`crate::pty::Sink`]), so it works for hidden panes and from the CLI (`hivetty record`).
//!
//! Only output and resizes are recorded, never keyboard input (it could hold passwords), and
//! secret-looking values in the output are masked before they are written ([`crate::castredact`]).

use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub struct Recorder {
    out: BufWriter<std::fs::File>,
    path: PathBuf,
    start: Instant,
    /// Trailing bytes of an incomplete UTF-8 sequence, kept for the next chunk.
    carry: Vec<u8>,
    last_flush: Instant,
    redactor: crate::castredact::Redactor,
}

/// JSON string literal for `s`.
fn json_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

impl Recorder {
    pub fn start(path: &Path, cols: u16, rows: u16, title: Option<&str>) -> std::io::Result<Recorder> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let file = std::fs::File::create(path)?;
        let mut out = BufWriter::new(file);
        let ts = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let mut header = serde_json::json!({
            "version": 2,
            "width": cols,
            "height": rows,
            "timestamp": ts,
            "env": { "TERM": "xterm-256color" },
        });
        if let Some(t) = title {
            header["title"] = hivetty_core::redact::redact(t).into();
        }
        writeln!(out, "{header}")?;
        Ok(Recorder { out, path: path.to_path_buf(), start: Instant::now(), carry: Vec::new(), last_flush: Instant::now(), redactor: crate::castredact::Redactor::new(cols, rows) })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn write(&mut self, events: Vec<crate::castredact::Event>) {
        for e in events {
            let _ = writeln!(self.out, "[{:.6}, \"{}\", {}]", e.t, e.code, json_str(&e.data));
        }
        // flush now and then so a crash loses little and the file can be watched live
        if self.last_flush.elapsed().as_millis() > 500 {
            let _ = self.out.flush();
            self.last_flush = Instant::now();
        }
    }

    pub fn output(&mut self, chunk: &[u8]) {
        let mut bytes = std::mem::take(&mut self.carry);
        bytes.extend_from_slice(chunk);
        let valid = valid_prefix(&bytes);
        self.carry = bytes.split_off(valid);
        if !bytes.is_empty() {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let e = self.redactor.output(self.now(), &text);
            self.write(e);
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        let e = self.redactor.resize(self.now(), cols, rows);
        self.write(e);
    }

    /// Finish the file. Returns its path.
    pub fn finish(self) -> PathBuf {
        self.path.clone()
    }
}

/// Also when a pane closes or the app exits mid-recording: write what is still held back.
impl Drop for Recorder {
    fn drop(&mut self) {
        let mut e = Vec::new();
        if !self.carry.is_empty() {
            let rest = std::mem::take(&mut self.carry);
            e = self.redactor.output(self.now(), &String::from_utf8_lossy(&rest));
        }
        e.extend(self.redactor.finish());
        self.write(e);
        let _ = self.out.flush();
    }
}

/// Length of `b` without a trailing incomplete UTF-8 sequence (invalid bytes elsewhere are left
/// for the lossy conversion).
fn valid_prefix(b: &[u8]) -> usize {
    let n = b.len();
    // look back at most 3 bytes for the start of a multi-byte sequence
    for back in 1..=n.min(3) {
        let c = b[n - back];
        if c & 0xC0 == 0x80 {
            continue; // continuation byte
        }
        let need = if c >= 0xF0 {
            4
        } else if c >= 0xE0 {
            3
        } else if c >= 0xC0 {
            2
        } else {
            1
        };
        return if back < need { n - back } else { n };
    }
    n
}

/// Default folder for recordings: Documents\Hivetty\recordings (or under HIVETTY_HOME). No
/// spaces, so the paths Hivetty prints are Ctrl+clickable.
pub fn default_dir() -> PathBuf {
    if let Some(h) = std::env::var_os("HIVETTY_HOME") {
        return PathBuf::from(h).join("recordings");
    }
    let docs = std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Documents")).filter(|p| p.is_dir()).unwrap_or_else(crate::config::data_dir);
    docs.join("Hivetty").join("recordings")
}

/// A file name for a new recording: `<name>-<yyyyMMdd-HHmmss>.cast`.
pub fn default_path(name: &str) -> PathBuf {
    let clean: String = name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let clean = clean.trim_matches('-');
    let clean = if clean.is_empty() { "terminal" } else { clean };
    let stamp = local_stamp();
    let dir = default_dir();
    let mut p = dir.join(format!("{clean}-{stamp}.cast"));
    let mut i = 2;
    while p.exists() {
        p = dir.join(format!("{clean}-{stamp}-{i}.cast"));
        i += 1;
    }
    p
}

fn local_stamp() -> String {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_split() {
        assert_eq!(valid_prefix(b"abc"), 3);
        let e = "é".as_bytes(); // 2 bytes
        assert_eq!(valid_prefix(&[b'a', e[0]]), 1);
        assert_eq!(valid_prefix(&[b'a', e[0], e[1]]), 3);
        let bee = "🐝".as_bytes(); // 4 bytes
        assert_eq!(valid_prefix(&bee[..3]), 0);
        assert_eq!(valid_prefix(bee), 4);
    }

    #[test]
    fn writes_asciicast() {
        let dir = std::env::temp_dir().join(format!("hivetty-rec-{}", std::process::id()));
        let path = dir.join("t.cast");
        let mut r = Recorder::start(&path, 80, 24, Some("demo")).unwrap();
        let bee = "🐝".as_bytes();
        r.output(b"\x1b]0;x\x07");
        r.output(b"MY_SECRET=topsecret\r\n");
        r.output(b"hello ");
        r.output(&bee[..2]);
        r.output(&bee[2..]);
        r.resize(100, 30);
        let p = r.finish();
        let text = std::fs::read_to_string(&p).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        let h: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(h["version"], 2);
        assert_eq!(h["width"], 80);
        assert_eq!(h["title"], "demo");
        let out: String = lines[1..]
            .iter()
            .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
            .filter(|v| v[1] == "o")
            .map(|v| v[2].as_str().unwrap().to_string())
            .collect();
        assert_eq!(out, "\x1b]0;x\x07MY_SECRET=*********\r\nhello 🐝");
        assert!(text.contains("\"r\", \"100x30\""));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// ---- app level ----

use crate::app::AppState;
use hivetty_core::layout::PaneId;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Debug, Clone, serde::Serialize)]
pub struct Active {
    pub pane: PaneId,
    pub path: String,
}

pub fn list(app: &AppHandle) -> Vec<Active> {
    app.state::<AppState>().ptys.recordings().into_iter().map(|(pane, p)| Active { pane, path: p.display().to_string() }).collect()
}

fn changed(app: &AppHandle) {
    let _ = app.emit("recordings", list(app));
}

/// Start recording `pane` (default: the focused one) to `path` (default: a new file in
/// Documents\Hivetty\recordings named after the workspace).
pub fn start(app: &AppHandle, pane: Option<PaneId>, path: Option<String>) -> anyhow::Result<(PaneId, PathBuf)> {
    let st = app.state::<AppState>();
    let (pane, name, title) = {
        let m = st.model.lock();
        let pane = pane.or(m.focused_pane()).ok_or_else(|| anyhow::anyhow!("no focused pane"))?;
        let ws = m.workspaces.iter().find(|w| w.surfaces.iter().any(|s| s.root.panes().contains(&pane)));
        let name = ws.map(|w| w.name.clone()).unwrap_or_else(|| "terminal".into());
        let title = m.panes.get(&pane).and_then(|p| p.title.clone()).unwrap_or_else(|| name.clone());
        (pane, name, title)
    };
    let path = match path.filter(|p| !p.trim().is_empty()) {
        Some(p) => {
            let mut p = PathBuf::from(p);
            if p.is_relative() {
                p = default_dir().join(p);
            }
            if p.extension().is_none() {
                p.set_extension("cast");
            }
            p
        }
        None => default_path(&name),
    };
    let out = st.ptys.record_start(pane, &path, Some(&title))?;
    changed(app);
    Ok((pane, out))
}

pub fn stop(app: &AppHandle, pane: Option<PaneId>) -> anyhow::Result<PathBuf> {
    let st = app.state::<AppState>();
    let pane = pane.or_else(|| st.model.lock().focused_pane()).ok_or_else(|| anyhow::anyhow!("no focused pane"))?;
    let p = st.ptys.record_stop(pane).ok_or_else(|| anyhow::anyhow!("that pane isn't being recorded"))?;
    changed(app);
    Ok(p)
}

/// Read a recording for the replay viewer.
pub fn read(path: &str) -> anyhow::Result<String> {
    let meta = std::fs::metadata(path)?;
    if meta.len() > 256 * 1024 * 1024 {
        anyhow::bail!("recording is too large to replay here ({} MB)", meta.len() / 1048576);
    }
    Ok(std::fs::read_to_string(path)?)
}

/// Native "open recording" picker (blocks the command thread, not the UI).
pub fn pick(app: &AppHandle) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let dir = default_dir();
    let _ = std::fs::create_dir_all(&dir);
    let mut d = app.dialog().file().set_title("Replay a recording").add_filter("Terminal recordings", &["cast"]).set_directory(dir);
    if let Some(w) = app.get_window("main") {
        d = d.set_parent(&w);
    }
    let p = d.blocking_pick_file()?.into_path().ok()?;
    Some(p.display().to_string())
}
