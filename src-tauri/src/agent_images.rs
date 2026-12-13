//! Images in a Claude Code session (pasted by the user, or returned by tools such as browser
//! screenshots), read straight from the session's transcript so they can be shown in Hivetty
//! without ever being written to disk. Claude Code itself only prints `[Image #N]`.
//!
//! The transcript is `<claude config>/projects/<project slug>/<session id>.jsonl`; each pane
//! knows its session id from the SessionStart hook. Files grow to many megabytes, so they are
//! indexed incrementally (new lines only) and an image's data is re-read from its line on demand.

use parking_lot::Mutex;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::OnceLock;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ImageMeta {
    /// Position in the session, stable as the transcript grows.
    pub index: usize,
    /// "pasted" (from the user) or "tool" (returned by a tool call).
    pub source: &'static str,
    /// "Image #3", "screenshot", "Read shot.png"...
    pub label: String,
    pub media_type: String,
    pub timestamp: Option<String>,
    /// Encoded size in bytes (approximate).
    pub size: usize,
}

#[derive(Serialize)]
pub struct ImageData {
    pub media_type: String,
    /// Base64, as stored in the transcript.
    pub data: String,
}

struct Entry {
    meta: ImageMeta,
    /// Byte range of the transcript line holding it, and which image of that line it is.
    line_start: u64,
    line_len: usize,
    nth: usize,
}

#[derive(Default)]
struct Index {
    path: PathBuf,
    /// Bytes consumed so far (always at a line boundary).
    offset: u64,
    entries: Vec<Entry>,
    /// tool_use id -> label for the tool that will return an image.
    tools: HashMap<String, String>,
}

fn cache() -> &'static Mutex<HashMap<String, Index>> {
    static C: OnceLock<Mutex<HashMap<String, Index>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

fn valid_session(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn claude_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
    home.join(".claude")
}

/// `<claude>/projects/*/<session>.jsonl`; the slug of the folder depends on the cwd Claude
/// started in, so look in every project rather than re-deriving it.
fn find_transcript(session: &str) -> Option<PathBuf> {
    let name = format!("{session}.jsonl");
    let projects = claude_dir().join("projects");
    std::fs::read_dir(projects).ok()?.filter_map(Result::ok).map(|d| d.path().join(&name)).find(|p| p.is_file())
}

/// PNG/JPEG/GIF/WebP from the first bytes of base64 data (tool results often omit media_type).
fn sniff(b64: &str) -> &'static str {
    if b64.starts_with("iVBOR") {
        "image/png"
    } else if b64.starts_with("/9j/") {
        "image/jpeg"
    } else if b64.starts_with("R0lG") {
        "image/gif"
    } else if b64.starts_with("UklGR") {
        "image/webp"
    } else {
        "image/png"
    }
}

fn short_tool(name: &str, input: &Value) -> String {
    let base = name.rsplit("__").next().unwrap_or(name);
    let file = input.get("file_path").or_else(|| input.get("path")).and_then(Value::as_str);
    match file {
        Some(f) => format!("{base} {}", f.rsplit(['\\', '/']).next().unwrap_or(f)),
        None => base.to_string(),
    }
}

/// Image blocks in one transcript line, in order: `(media_type, base64, label, source)`.
fn images_in(line: &Value, tools: &HashMap<String, String>) -> Vec<(String, String, String, &'static str)> {
    let mut out = Vec::new();
    let Some(content) = line.pointer("/message/content").and_then(Value::as_array) else { return out };
    let pastes: Vec<u64> = line.get("imagePasteIds").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
    let mut pasted = 0;
    let push = |out: &mut Vec<_>, block: &Value, label: String, source| {
        let Some(src) = block.get("source") else { return };
        let Some(data) = src.get("data").and_then(Value::as_str) else { return };
        let mt = src.get("media_type").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| sniff(data).to_string());
        out.push((mt, data.to_string(), label, source));
    };
    for block in content {
        match block.get("type").and_then(Value::as_str) {
            Some("image") => {
                let label = match pastes.get(pasted) {
                    Some(n) => format!("Image #{n}"),
                    None => "Pasted image".into(),
                };
                pasted += 1;
                push(&mut out, block, label, "pasted");
            }
            Some("tool_result") => {
                let label = block.get("tool_use_id").and_then(Value::as_str).and_then(|id| tools.get(id)).cloned().unwrap_or_else(|| "tool".into());
                for inner in block.get("content").and_then(Value::as_array).into_iter().flatten() {
                    if inner.get("type").and_then(Value::as_str) == Some("image") {
                        push(&mut out, inner, label.clone(), "tool");
                    }
                }
            }
            _ => {}
        }
    }
    out
}

impl Index {
    /// Index lines appended since the last call. A partial last line is left for next time.
    fn refresh(&mut self) -> std::io::Result<()> {
        let mut f = std::fs::File::open(&self.path)?;
        let len = f.metadata()?.len();
        if len < self.offset {
            // rewritten from scratch
            *self = Index { path: std::mem::take(&mut self.path), ..Default::default() };
        }
        if len == self.offset {
            return Ok(());
        }
        f.seek(SeekFrom::Start(self.offset))?;
        let mut buf = Vec::with_capacity((len - self.offset) as usize);
        f.take(len - self.offset).read_to_end(&mut buf)?;
        let mut pos = 0;
        while let Some(nl) = buf[pos..].iter().position(|&b| b == b'\n') {
            let line = &buf[pos..pos + nl];
            let start = self.offset + pos as u64;
            self.index_line(line, start);
            pos += nl + 1;
        }
        self.offset += pos as u64;
        Ok(())
    }

    fn index_line(&mut self, line: &[u8], start: u64) {
        let has = |needle: &[u8]| line.windows(needle.len()).any(|w| w == needle);
        let tool_use = has(b"\"tool_use\"");
        let image = has(b"\"image\"");
        if !tool_use && !image {
            return;
        }
        let Ok(v) = serde_json::from_slice::<Value>(line) else { return };
        match v.get("type").and_then(Value::as_str) {
            Some("assistant") if tool_use => {
                for b in v.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
                    if b.get("type").and_then(Value::as_str) == Some("tool_use") {
                        if let (Some(id), Some(name)) = (b.get("id").and_then(Value::as_str), b.get("name").and_then(Value::as_str)) {
                            self.tools.insert(id.to_string(), short_tool(name, b.get("input").unwrap_or(&Value::Null)));
                        }
                    }
                }
            }
            // "api-request-blob" lines repeat images already seen; only user turns are new.
            Some("user") if image => {
                let ts = v.get("timestamp").and_then(Value::as_str).map(str::to_string);
                for (nth, (media_type, data, label, source)) in images_in(&v, &self.tools).into_iter().enumerate() {
                    let index = self.entries.len();
                    self.entries.push(Entry {
                        meta: ImageMeta { index, source, label, media_type, timestamp: ts.clone(), size: data.len() * 3 / 4 },
                        line_start: start,
                        line_len: line.len(),
                        nth,
                    });
                }
            }
            _ => {}
        }
    }
}

fn with_index<T>(session: &str, f: impl FnOnce(&mut Index) -> anyhow::Result<T>) -> anyhow::Result<T> {
    if !valid_session(session) {
        anyhow::bail!("bad session id");
    }
    let mut c = cache().lock();
    if !c.get(session).is_some_and(|i| i.path.is_file()) {
        let path = find_transcript(session).ok_or_else(|| anyhow::anyhow!("no transcript for session {session}"))?;
        c.insert(session.to_string(), Index { path, ..Default::default() });
    }
    let idx = c.get_mut(session).expect("just inserted");
    idx.refresh()?;
    f(idx)
}

/// Every image in a Claude Code session so far (empty if there's no transcript yet).
pub fn list(session: &str) -> anyhow::Result<Vec<ImageMeta>> {
    match with_index(session, |i| Ok(i.entries.iter().map(|e| e.meta.clone()).collect())) {
        Err(e) if e.to_string().starts_with("no transcript") => Ok(Vec::new()),
        r => r,
    }
}

/// One image's data.
pub fn get(session: &str, index: usize) -> anyhow::Result<ImageData> {
    let (path, start, len, nth, mt) = with_index(session, |i| {
        let e = i.entries.get(index).ok_or_else(|| anyhow::anyhow!("no image {index}"))?;
        Ok((i.path.clone(), e.line_start, e.line_len, e.nth, e.meta.media_type.clone()))
    })?;
    let mut f = std::fs::File::open(path)?;
    f.seek(SeekFrom::Start(start))?;
    let mut buf = vec![0; len];
    f.read_exact(&mut buf)?;
    let v: Value = serde_json::from_slice(&buf)?;
    let (_, data, _, _) = images_in(&v, &HashMap::new()).into_iter().nth(nth).ok_or_else(|| anyhow::anyhow!("image {index} moved"))?;
    Ok(ImageData { media_type: mt, data })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn indexes_pasted_and_tool_images_incrementally() {
        let dir = std::env::temp_dir().join(format!("hivetty-agent-images-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.jsonl");
        let pasted = json!({"type":"user","timestamp":"t1","imagePasteIds":[3],"message":{"content":[{"type":"text","text":"[Image #3]"},{"type":"image","source":{"type":"base64","media_type":"image/jpeg","data":"/9j/AAAA"}}]}});
        let call = json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"tu1","name":"mcp__claude-in-chrome__computer","input":{"action":"screenshot"}}]}});
        let result = json!({"type":"user","timestamp":"t2","message":{"content":[{"type":"tool_result","tool_use_id":"tu1","content":[{"type":"image","source":{"type":"base64","data":"iVBORw0K"}}]}]}});
        let blob = json!({"type":"api-request-blob","message":{"content":[{"type":"image","source":{"type":"base64","data":"iVBORw0K"}}]}});
        std::fs::write(&path, format!("{pasted}\n{call}\n{blob}\n")).unwrap();

        let mut idx = Index { path: path.clone(), ..Default::default() };
        idx.refresh().unwrap();
        assert_eq!(idx.entries.len(), 1);
        assert_eq!((idx.entries[0].meta.label.as_str(), idx.entries[0].meta.source), ("Image #3", "pasted"));

        // a half-written line isn't indexed until it's complete
        let r = result.to_string();
        let (a, b) = r.split_at(20);
        std::fs::write(&path, format!("{pasted}\n{call}\n{blob}\n{a}")).unwrap();
        idx.refresh().unwrap();
        assert_eq!(idx.entries.len(), 1);
        std::fs::write(&path, format!("{pasted}\n{call}\n{blob}\n{a}{b}\n")).unwrap();
        idx.refresh().unwrap();
        assert_eq!(idx.entries.len(), 2);
        let shot = &idx.entries[1];
        assert_eq!((shot.meta.label.as_str(), shot.meta.source, shot.meta.media_type.as_str()), ("computer", "tool", "image/png"));

        // data comes back from the right line
        let mut f = std::fs::File::open(&path).unwrap();
        f.seek(SeekFrom::Start(shot.line_start)).unwrap();
        let mut buf = vec![0; shot.line_len];
        f.read_exact(&mut buf).unwrap();
        let v: Value = serde_json::from_slice(&buf).unwrap();
        assert_eq!(images_in(&v, &HashMap::new())[shot.nth].1, "iVBORw0K");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rejects_odd_session_ids() {
        assert!(!valid_session("../x"));
        assert!(!valid_session(""));
        assert!(valid_session("679806a6-1035-4e50-aa4e-88701016bc35"));
    }
}
