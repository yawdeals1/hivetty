//! Token and cost usage of coding agents, read from their own logs:
//! - Claude Code: `<config>/projects/<slug>/<session>.jsonl` (plus subagent transcripts), one
//!   `usage` block per assistant message. Streaming writes the same message on several lines,
//!   so messages are counted once by id.
//! - Codex: `<CODEX_HOME>/sessions/YYYY/MM/DD/rollout-*-<session>.jsonl`, `token_count` events,
//!   which also carry the account's rate-limit windows.
//!
//! Files are indexed incrementally (only new lines are read), like the transcript images.
//! Totals are given per pane (its current agent session) and per account (rolling windows).
//! Cost is an estimate at Anthropic API list prices; on a subscription nothing is billed per
//! token, but it shows relative spend. Codex has no price table here (tokens only).

use crate::app::{now_ms, AppState};
use hivetty_core::layout::PaneId;
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, UNIX_EPOCH};
use tauri::{AppHandle, Manager};

const HOUR: u64 = 3_600_000;
const DAY: u64 = 24 * HOUR;
/// Claude plan limits reset in 5-hour blocks that start at the first message after the last one.
const BLOCK: u64 = 5 * HOUR;
/// How far back account totals look.
const HORIZON: u64 = 7 * DAY;

#[derive(Serialize, Clone, Copy, Default, Debug, PartialEq)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cache_write: u64,
    pub cache_read: u64,
    /// Estimated USD at API list prices.
    pub cost: f64,
    /// Some messages used a model without a known price (cost is a lower bound).
    pub unpriced: bool,
    pub messages: u64,
}

impl Tokens {
    fn add(&mut self, m: &Msg) {
        self.input += m.input;
        self.output += m.output;
        self.cache_write += m.cw5 + m.cw1h;
        self.cache_read += m.cr;
        self.messages += 1;
        match m.cost {
            Some(c) => self.cost += c,
            None => self.unpriced = true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Msg {
    ts: u64,
    input: u64,
    output: u64,
    cw5: u64,
    cw1h: u64,
    cr: u64,
    cost: Option<f64>,
}

/// $ per million tokens: (input, output, cache read). Cache writes are 1.25x input (5 minutes)
/// and 2x input (1 hour). Matched on the model id, most specific first.
const PRICES: &[(&str, f64, f64, f64)] = &[
    ("fable-5-2", 8.0, 40.0, 0.20),
    ("mythos-5-2", 8.0, 40.0, 0.20),
    ("fable-5-1", 10.0, 50.0, 0.25),
    ("mythos-5-1", 10.0, 50.0, 0.25),
    ("fable-5", 10.0, 50.0, 1.0),
    ("mythos-5", 10.0, 50.0, 1.0),
    ("mythos", 10.0, 50.0, 1.0),
    ("opus-5-5", 4.0, 20.0, 0.20),
    ("opus-5", 5.0, 25.0, 0.50),
    ("opus-4-8", 5.0, 25.0, 0.50),
    ("opus-4-7", 5.0, 25.0, 0.50),
    ("opus-4-6", 5.0, 25.0, 0.50),
    ("opus-4-5", 5.0, 25.0, 0.50),
    ("opus-4", 15.0, 75.0, 1.50),
    ("3-opus", 15.0, 75.0, 1.50),
    ("sonnet-5-5", 2.0, 10.0, 0.10),
    ("sonnet-5", 2.0, 10.0, 0.20),
    ("sonnet-4", 3.0, 15.0, 0.30),
    ("3-7-sonnet", 3.0, 15.0, 0.30),
    ("3-5-sonnet", 3.0, 15.0, 0.30),
    ("haiku-5-5", 0.10, 0.50, 0.01),
    ("haiku-4-5", 1.0, 5.0, 0.10),
    ("3-5-haiku", 0.80, 4.0, 0.08),
    ("3-haiku", 0.25, 1.25, 0.03),
];

fn price(model: &str) -> Option<(f64, f64, f64)> {
    let m = model.to_ascii_lowercase();
    PRICES.iter().find(|(k, ..)| m.contains(k)).map(|(_, i, o, r)| (*i, *o, *r))
}

fn cost(model: &str, input: u64, output: u64, cw5: u64, cw1h: u64, cr: u64) -> Option<f64> {
    let (i, o, r) = price(model)?;
    let mt = |n: u64| n as f64 / 1e6;
    Some(mt(input) * i + mt(output) * o + mt(cw5) * i * 1.25 + mt(cw1h) * i * 2.0 + mt(cr) * r)
}

/// "2026-12-17T10:20:30.123Z" (or with an offset) -> unix millis.
pub fn parse_ts(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, se) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
    let mut ms = 0i64;
    let mut rest = &s[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        let digits: String = frac.chars().take_while(|c| c.is_ascii_digit()).collect();
        rest = &frac[digits.len()..];
        let d3: String = digits.chars().chain("000".chars()).take(3).collect();
        ms = d3.parse().unwrap_or(0);
    }
    let offset = match rest.as_bytes().first() {
        Some(b'+') | Some(b'-') if rest.len() >= 6 => {
            let sign = if rest.starts_with('-') { -1 } else { 1 };
            sign * (rest[1..3].parse::<i64>().ok()? * 3600 + rest[4..6].parse::<i64>().ok()? * 60)
        }
        _ => 0,
    };
    // days from civil (Howard Hinnant)
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (mo + if mo > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let secs = days * 86400 + h * 3600 + mi * 60 + se - offset;
    (secs >= 0).then(|| (secs * 1000 + ms) as u64)
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct RateLimit {
    /// "5h", "weekly", ...
    pub label: String,
    pub used_percent: f64,
    pub window_minutes: Option<u64>,
    /// Unix millis
    pub resets_at: Option<u64>,
}

#[derive(Default)]
struct FileIndex {
    offset: u64,
    /// Claude: message id -> usage (the last line for an id wins). Codex: one entry per event.
    msgs: HashMap<String, Msg>,
    /// Codex: model from the latest turn_context, and the latest rate limits seen.
    model: String,
    limits: Option<(u64, Vec<RateLimit>)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Claude,
    Codex,
}

fn files() -> &'static Mutex<HashMap<PathBuf, FileIndex>> {
    static F: OnceLock<Mutex<HashMap<PathBuf, FileIndex>>> = OnceLock::new();
    F.get_or_init(Default::default)
}

fn has(line: &[u8], needle: &[u8]) -> bool {
    line.windows(needle.len()).any(|w| w == needle)
}

fn u(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(Value::as_u64).unwrap_or(0)
}

impl FileIndex {
    fn refresh(&mut self, path: &Path, kind: Kind) -> std::io::Result<()> {
        let mut f = std::fs::File::open(path)?;
        let len = f.metadata()?.len();
        if len < self.offset {
            *self = FileIndex::default();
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
            let at = self.offset + pos as u64;
            match kind {
                Kind::Claude => self.claude_line(line, at),
                Kind::Codex => self.codex_line(line, at),
            }
            pos += nl + 1;
        }
        self.offset += pos as u64;
        Ok(())
    }

    fn claude_line(&mut self, line: &[u8], at: u64) {
        // cheap filter: big tool-result lines never carry usage
        if !has(line, b"\"usage\"") || !has(line, b"\"assistant\"") {
            return;
        }
        let Ok(v) = serde_json::from_slice::<Value>(line) else { return };
        if v.get("type").and_then(Value::as_str) != Some("assistant") {
            return;
        }
        let Some(msg) = v.get("message") else { return };
        let Some(us) = msg.get("usage") else { return };
        let model = msg.get("model").and_then(Value::as_str).unwrap_or("");
        if model == "<synthetic>" {
            return;
        }
        let cc = us.get("cache_creation");
        let (cw5, cw1h) = match cc {
            Some(c) if c.is_object() => (u(c, "ephemeral_5m_input_tokens"), u(c, "ephemeral_1h_input_tokens")),
            _ => (u(us, "cache_creation_input_tokens"), 0),
        };
        let (input, output, cr) = (u(us, "input_tokens"), u(us, "output_tokens"), u(us, "cache_read_input_tokens"));
        let ts = v.get("timestamp").and_then(Value::as_str).and_then(parse_ts).unwrap_or(0);
        let id = msg.get("id").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("@{at}"));
        let m = Msg { ts, input, output, cw5, cw1h, cr, cost: cost(model, input, output, cw5, cw1h, cr) };
        self.msgs.insert(id, m);
    }

    fn codex_line(&mut self, line: &[u8], at: u64) {
        let tc = has(line, b"\"token_count\"");
        if !tc && !has(line, b"\"turn_context\"") {
            return;
        }
        let Ok(v) = serde_json::from_slice::<Value>(line) else { return };
        let p = v.get("payload").unwrap_or(&Value::Null);
        if v.get("type").and_then(Value::as_str) == Some("turn_context") {
            if let Some(m) = p.get("model").and_then(Value::as_str) {
                self.model = m.to_string();
            }
            return;
        }
        if p.get("type").and_then(Value::as_str) != Some("token_count") {
            return;
        }
        let ts = v.get("timestamp").and_then(Value::as_str).and_then(parse_ts).unwrap_or(0);
        if let Some(last) = p.pointer("/info/last_token_usage") {
            let cached = u(last, "cached_input_tokens");
            let input = u(last, "input_tokens").saturating_sub(cached);
            let output = u(last, "output_tokens");
            if input + output + cached > 0 {
                self.msgs.insert(format!("@{at}"), Msg { ts, input, output, cw5: 0, cw1h: 0, cr: cached, cost: None });
            }
        }
        if let Some(rl) = p.get("rate_limits").filter(|r| r.is_object()) {
            let mut out = Vec::new();
            for key in ["primary", "secondary"] {
                let Some(w) = rl.get(key).filter(|w| w.is_object()) else { continue };
                let Some(used) = w.get("used_percent").and_then(Value::as_f64) else { continue };
                let mins = w.get("window_minutes").and_then(Value::as_u64);
                let resets = w
                    .get("resets_at")
                    .and_then(Value::as_u64)
                    .map(|s| if s < 10_000_000_000 { s * 1000 } else { s })
                    .or_else(|| w.get("resets_in_seconds").and_then(Value::as_u64).map(|s| ts + s * 1000));
                let label = match mins {
                    Some(m) if m <= 300 => format!("{}h", m.div_ceil(60)),
                    Some(m) if m >= 10_000 => "weekly".into(),
                    Some(m) => format!("{}d", m.div_ceil(1440)),
                    None => key.into(),
                };
                out.push(RateLimit { label, used_percent: used, window_minutes: mins, resets_at: resets });
            }
            if !out.is_empty() {
                self.limits = Some((ts, out));
            }
        }
    }
}

/// Index `path` (new lines only) and hand back its messages and the newest rate limits.
fn indexed(path: &Path, kind: Kind) -> (Vec<Msg>, Option<(u64, Vec<RateLimit>)>) {
    let mut all = files().lock();
    let idx = all.entry(path.to_path_buf()).or_default();
    if let Err(e) = idx.refresh(path, kind) {
        if e.kind() == std::io::ErrorKind::NotFound {
            all.remove(path);
        }
        return (Vec::new(), None);
    }
    (idx.msgs.values().cloned().collect(), idx.limits.clone())
}

fn mtime(p: &Path) -> u64 {
    std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn jsonl_in(dir: &Path, since: u64, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "jsonl") && mtime(&p) >= since {
            out.push(p);
        }
    }
}

/// A Claude config folder's transcripts touched since `since`, subagent transcripts included.
fn claude_files(dir: &Path, since: u64) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for proj in std::fs::read_dir(dir.join("projects")).into_iter().flatten().flatten() {
        let proj = proj.path();
        if mtime(&proj) < since && !proj.is_dir() {
            continue;
        }
        jsonl_in(&proj, since, &mut out);
        // <project>/<session>/subagents/*.jsonl
        for sess in std::fs::read_dir(&proj).into_iter().flatten().flatten() {
            let sub = sess.path().join("subagents");
            if sub.is_dir() {
                jsonl_in(&sub, since, &mut out);
            }
        }
    }
    out
}

/// One Claude session's transcript and its subagents', in any of the account folders.
fn claude_session_files(dirs: &[PathBuf], session: &str) -> Vec<PathBuf> {
    let name = format!("{session}.jsonl");
    for d in dirs {
        for proj in std::fs::read_dir(d.join("projects")).into_iter().flatten().flatten() {
            let main = proj.path().join(&name);
            if main.is_file() {
                let mut out = vec![main];
                jsonl_in(&proj.path().join(session).join("subagents"), 0, &mut out);
                return out;
            }
        }
    }
    Vec::new()
}

/// Codex rollouts touched since `since` (sessions/YYYY/MM/DD/*.jsonl).
fn codex_files(dir: &Path, since: u64) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![(dir.join("sessions"), 0)];
    while let Some((d, depth)) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth < 3 && mtime(&p) >= since.saturating_sub(DAY) {
                    stack.push((p, depth + 1));
                }
            } else if p.extension().is_some_and(|x| x == "jsonl") && mtime(&p) >= since {
                out.push(p);
            }
        }
    }
    out
}

fn codex_session_file(dirs: &[PathBuf], session: &str, since: u64) -> Option<PathBuf> {
    dirs.iter().flat_map(|d| codex_files(d, since)).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().contains(session)))
}

#[derive(Serialize, Clone, Default)]
pub struct AccountUsage {
    pub tool: String,
    pub id: String,
    pub name: String,
    /// The current 5-hour block (Claude) / last 5 hours (Codex).
    pub block: Tokens,
    /// When the current 5-hour block ends (Claude), unix millis.
    pub block_resets: Option<u64>,
    pub today: Tokens,
    pub week: Tokens,
    /// Codex reports how much of each plan window is used.
    pub limits: Vec<RateLimit>,
}

#[derive(Serialize, Clone, Default)]
pub struct Summary {
    pub panes: HashMap<PaneId, Tokens>,
    pub accounts: Vec<AccountUsage>,
    pub at: u64,
}

/// Current 5-hour block of `msgs` (sorted by time): its start, if one is still open at `now`.
fn current_block(msgs: &[Msg], now: u64) -> Option<u64> {
    let mut start: Option<u64> = None;
    for m in msgs.iter().filter(|m| m.ts > 0) {
        match start {
            Some(s) if m.ts < s + BLOCK => {}
            _ => start = Some(m.ts - m.ts % HOUR),
        }
    }
    start.filter(|s| now < s + BLOCK)
}

fn local_midnight(now: u64) -> u64 {
    // the machine's UTC offset, from the C runtime's view of local time
    let offset_ms = local_offset_ms();
    let local = now as i64 + offset_ms;
    (local - local.rem_euclid(DAY as i64) - offset_ms).max(0) as u64
}

fn local_offset_ms() -> i64 {
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    let mut tz: TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
    let r = unsafe { GetTimeZoneInformation(&mut tz) };
    // 2 = daylight saving time in effect
    let bias = tz.Bias + if r == 2 { tz.DaylightBias } else { tz.StandardBias };
    -(bias as i64) * 60_000
}

fn account_usage(tool: &str, id: &str, name: &str, dir: &Path, now: u64) -> AccountUsage {
    let since = now.saturating_sub(HORIZON);
    let paths = if tool == "codex" { codex_files(dir, since) } else { claude_files(dir, since) };
    let mut msgs = Vec::new();
    let mut limits: Option<(u64, Vec<RateLimit>)> = None;
    for p in paths {
        let (m, l) = indexed(&p, if tool == "codex" { Kind::Codex } else { Kind::Claude });
        msgs.extend(m.into_iter().filter(|m| m.ts >= since));
        if let Some(l) = l {
            if limits.as_ref().is_none_or(|(t, _)| l.0 > *t) {
                limits = Some(l);
            }
        }
    }
    msgs.sort_by_key(|m| m.ts);
    let mut a = AccountUsage { tool: tool.into(), id: id.into(), name: name.into(), ..Default::default() };
    let midnight = local_midnight(now);
    let block = if tool == "codex" { Some(now.saturating_sub(BLOCK)) } else { current_block(&msgs, now) };
    if tool != "codex" {
        a.block_resets = block.map(|s| s + BLOCK);
    }
    for m in &msgs {
        a.week.add(m);
        if m.ts >= midnight {
            a.today.add(m);
        }
        if block.is_some_and(|b| m.ts >= b) {
            a.block.add(m);
        }
    }
    // Codex windows that already reset are stale
    a.limits = limits.map(|(_, l)| l.into_iter().map(|mut r| {
        if r.resets_at.is_some_and(|t| t <= now) {
            r.used_percent = 0.0;
        }
        r
    }).collect()).unwrap_or_default();
    a
}

fn cached_summary() -> &'static Mutex<Option<Summary>> {
    static S: OnceLock<Mutex<Option<Summary>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// Usage per pane and per account. Recomputed at most every few seconds.
pub fn summary(app: &AppHandle) -> Summary {
    let cache = cached_summary();
    let mut guard = cache.lock();
    let now = now_ms();
    if let Some(s) = guard.as_ref().filter(|s| now.saturating_sub(s.at) < 4000) {
        return s.clone();
    }
    let accounts = crate::accounts::account_dirs(app);
    let claude_dirs: Vec<PathBuf> = accounts.iter().filter(|a| a.0 == "claude").map(|a| a.3.clone()).collect();
    let codex_dirs: Vec<PathBuf> = accounts.iter().filter(|a| a.0 == "codex").map(|a| a.3.clone()).collect();
    let sessions: Vec<(PaneId, String, String)> = {
        let st = app.state::<AppState>();
        let m = st.model.lock();
        m.panes.values().filter_map(|p| p.agent.as_ref().map(|a| (p.id, a.agent.clone(), a.session_id.clone()))).collect()
    };
    let mut panes = HashMap::new();
    for (pane, agent, session) in sessions {
        let (paths, kind) = match agent.as_str() {
            "claude" => (claude_session_files(&claude_dirs, &session), Kind::Claude),
            "codex" => (codex_session_file(&codex_dirs, &session, now.saturating_sub(30 * DAY)).into_iter().collect(), Kind::Codex),
            _ => continue,
        };
        let mut t = Tokens::default();
        for p in paths {
            for m in indexed(&p, kind).0 {
                t.add(&m);
            }
        }
        if t.messages > 0 {
            panes.insert(pane, t);
        }
    }
    let accounts = accounts.iter().filter(|a| a.3.is_dir()).map(|(tool, id, name, dir)| account_usage(tool, id, name, dir, now)).collect();
    let s = Summary { panes, accounts, at: now };
    *guard = Some(s.clone());
    s
}

/// Warm the index in the background at startup, so the first look at the board is quick.
pub fn warm(app: AppHandle) {
    std::thread::Builder::new()
        .name("usage-index".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(5));
            summary(&app);
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn timestamps() {
        assert_eq!(parse_ts("1970-01-01T00:00:01.5Z"), Some(1500));
        assert_eq!(parse_ts("2026-12-17T10:00:00.000Z"), Some(1_797_501_600_000));
        assert_eq!(parse_ts("2026-12-17T12:00:00+02:00"), Some(1_797_501_600_000));
        assert_eq!(parse_ts("nope"), None);
    }

    #[test]
    fn prices_match_most_specific() {
        assert_eq!(price("claude-opus-5-5"), Some((4.0, 20.0, 0.20)));
        assert_eq!(price("claude-opus-5"), Some((5.0, 25.0, 0.50)));
        assert_eq!(price("claude-opus-4-1-20250805"), Some((15.0, 75.0, 1.50)));
        assert_eq!(price("claude-sonnet-4-5-20250929"), Some((3.0, 15.0, 0.30)));
        assert_eq!(price("claude-haiku-4-5"), Some((1.0, 5.0, 0.10)));
        assert_eq!(price("gpt-5"), None);
        // 1M input + 1M 5m-cache writes on Opus 5.5 = $4 + $5
        assert!((cost("claude-opus-5-5", 1_000_000, 0, 1_000_000, 0, 0).unwrap() - 9.0).abs() < 1e-9);
    }

    #[test]
    fn claude_transcript_counts_each_message_once() {
        let dir = std::env::temp_dir().join(format!("hivetty-usage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("s.jsonl");
        let line = |id: &str, out: u64| json!({"type":"assistant","timestamp":"2026-12-17T10:00:00Z","message":{"id":id,"model":"claude-opus-5-5","usage":{"input_tokens":10,"output_tokens":out,"cache_read_input_tokens":1000,"cache_creation":{"ephemeral_5m_input_tokens":0,"ephemeral_1h_input_tokens":100}}}}).to_string();
        // streaming repeats a message; a user line in between has no usage
        std::fs::write(&p, format!("{}\n{}\n{{\"type\":\"user\"}}\n{}\n", line("m1", 5), line("m1", 50), line("m2", 7))).unwrap();
        let mut idx = FileIndex::default();
        idx.refresh(&p, Kind::Claude).unwrap();
        let mut t = Tokens::default();
        idx.msgs.values().for_each(|m| t.add(m));
        assert_eq!((t.messages, t.input, t.output, t.cache_read, t.cache_write), (2, 20, 57, 2000, 200));
        assert!(!t.unpriced && t.cost > 0.0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn codex_rollout_tokens_and_limits() {
        let mut idx = FileIndex::default();
        let ev = json!({"timestamp":"2026-12-17T10:00:00Z","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":1200,"cached_input_tokens":1000,"output_tokens":30}},"rate_limits":{"primary":{"used_percent":42.0,"window_minutes":300,"resets_in_seconds":600},"secondary":{"used_percent":7.5,"window_minutes":10080}}}}).to_string();
        idx.codex_line(ev.as_bytes(), 0);
        let m = idx.msgs.values().next().unwrap();
        assert_eq!((m.input, m.cr, m.output), (200, 1000, 30));
        let (_, l) = idx.limits.clone().unwrap();
        assert_eq!(l[0].label, "5h");
        assert_eq!(l[0].resets_at, Some(1_797_501_600_000 + 600_000));
        assert_eq!(l[1].label, "weekly");
    }

    #[test]
    fn five_hour_blocks() {
        let m = |ts| Msg { ts, input: 1, output: 0, cw5: 0, cw1h: 0, cr: 0, cost: None };
        let t0 = 1_797_501_600_000 + 20 * 60_000; // 10:20
        let msgs = vec![m(t0), m(t0 + 2 * HOUR), m(t0 + 6 * HOUR)];
        // the third message started a new block at 16:00
        assert_eq!(current_block(&msgs, t0 + 6 * HOUR + 1), Some(t0 - 20 * 60_000 + 6 * HOUR));
        assert_eq!(current_block(&msgs[..2], t0 + 2 * HOUR), Some(t0 - 20 * 60_000));
        assert_eq!(current_block(&msgs[..2], t0 + 5 * HOUR), None);
    }
}
