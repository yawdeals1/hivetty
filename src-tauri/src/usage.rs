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
//!
//! Also read from the logs: when an account hits its plan limit (Claude writes a synthetic
//! "usage_limit_reached" message with the reset time; Codex reports a window at 100%), which
//! drives account routing (`routing.rs`). A session moved to another account has its transcript
//! copied there; the copied part is remembered (`foreign`) so it still counts for the account
//! that ran it, never twice. Daily totals are kept in `<data>/usage-history.json`, so history
//! outlives the agents' own transcript cleanup.

use crate::app::{now_ms, AppState};
use hivetty_core::layout::PaneId;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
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

#[derive(Serialize, Deserialize, Clone, Copy, Default, Debug, PartialEq)]
#[serde(default)]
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
    /// Byte offset of the line in its file (to tell copied lines apart).
    at: u64,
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
    ("opus-5-6", 4.0, 20.0, 0.20),
    ("opus-5-5", 4.0, 20.0, 0.20),
    ("opus-5", 5.0, 25.0, 0.50),
    ("opus-4-8", 5.0, 25.0, 0.50),
    ("opus-4-7", 5.0, 25.0, 0.50),
    ("opus-4-6", 5.0, 25.0, 0.50),
    ("opus-4-5", 5.0, 25.0, 0.50),
    ("opus-4", 15.0, 75.0, 1.50),
    ("3-opus", 15.0, 75.0, 1.50),
    ("sonnet-5-6", 2.0, 10.0, 0.10),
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

/// Models with a fast mode, which costs twice the standard price for every kind of token.
const FAST: &[&str] = &["fable-5-2", "mythos-5-2", "opus-5"];

/// Haiku 5.5 requests with a longer prompt than this (cached tokens included) cost 5x.
const HAIKU_LONG_PROMPT: u64 = 100_000;

fn cost(model: &str, fast: bool, input: u64, output: u64, cw5: u64, cw1h: u64, cr: u64) -> Option<f64> {
    let (i, o, r) = price(model)?;
    let m = model.to_ascii_lowercase();
    let mut factor = 1.0;
    if fast && FAST.iter().any(|k| m.contains(k)) {
        factor *= 2.0;
    }
    if m.contains("haiku-5-5") && input + cw5 + cw1h + cr > HAIKU_LONG_PROMPT {
        factor *= 5.0;
    }
    let mt = |n: u64| n as f64 / 1e6;
    Some(factor * (mt(input) * i + mt(output) * o + mt(cw5) * i * 1.25 + mt(cw1h) * i * 2.0 + mt(cr) * r))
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

/// An account ran into its plan limit.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct LimitHit {
    /// When it happened (unix millis).
    pub ts: u64,
    /// When the limit resets (unix millis).
    pub until: u64,
    /// "five_hour", "seven_day", "5h", "weekly", ...
    pub kind: String,
    /// Byte offset of the line in its file.
    #[serde(skip)]
    pub at: u64,
    /// The line was written by another session than its file's: a fork carried it along.
    #[serde(skip)]
    pub forked: bool,
    /// Session that wrote the line, when it says.
    #[serde(skip)]
    pub session: Option<String>,
}

#[derive(Default)]
struct FileIndex {
    offset: u64,
    /// Claude: message id -> usage (the last line for an id wins). Codex: one entry per event.
    msgs: HashMap<String, Msg>,
    /// Codex: model from the latest turn_context, and the latest rate limits seen.
    model: String,
    limits: Option<(u64, Vec<RateLimit>)>,
    /// The newest limit hit in this file.
    limit: Option<LimitHit>,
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
            let ts = v.get("timestamp").and_then(Value::as_str).and_then(parse_ts).unwrap_or(0);
            if let Some(hit) = claude_limit(&v, ts, at) {
                self.note_limit(hit);
            }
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
        let fast = us.get("speed").and_then(Value::as_str) == Some("fast");
        let m = Msg { ts, at, input, output, cw5, cw1h, cr, cost: cost(model, fast, input, output, cw5, cw1h, cr) };
        self.msgs.insert(id, m);
    }

    fn note_limit(&mut self, hit: LimitHit) {
        if self.limit.as_ref().is_none_or(|l| hit.ts >= l.ts) {
            self.limit = Some(hit);
        }
    }

    fn codex_line(&mut self, line: &[u8], at: u64) {
        let tc = has(line, b"\"token_count\"");
        let err = has(line, b"usage limit");
        if !tc && !err && !has(line, b"\"turn_context\"") {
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
        let ts = v.get("timestamp").and_then(Value::as_str).and_then(parse_ts).unwrap_or(0);
        if p.get("type").and_then(Value::as_str) == Some("error") {
            let text = p.get("message").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
            if text.contains("usage limit") {
                // the reset time is in the latest rate limits, when Codex sent them
                let until = self.limits.as_ref().and_then(|(_, l)| l.iter().filter_map(|r| r.resets_at).filter(|t| *t > ts).max()).unwrap_or(ts + HOUR);
                self.note_limit(LimitHit { ts, until, kind: "usage".into(), at, forked: false, session: None });
            }
            return;
        }
        if p.get("type").and_then(Value::as_str) != Some("token_count") {
            return;
        }
        if let Some(last) = p.pointer("/info/last_token_usage") {
            let cached = u(last, "cached_input_tokens");
            let input = u(last, "input_tokens").saturating_sub(cached);
            let output = u(last, "output_tokens");
            if input + output + cached > 0 {
                self.msgs.insert(format!("@{at}"), Msg { ts, at, input, output, cw5: 0, cw1h: 0, cr: cached, cost: None });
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
            if let Some(full) = out.iter().filter(|r| r.used_percent >= 100.0).max_by_key(|r| r.resets_at.unwrap_or(0)) {
                let until = full.resets_at.filter(|t| *t > ts).unwrap_or(ts + HOUR);
                self.note_limit(LimitHit { ts, until, kind: full.label.clone(), at, forked: false, session: None });
            }
            if !out.is_empty() {
                self.limits = Some((ts, out));
            }
        }
    }
}

/// A Claude "you've hit your limit" message: `apiError: usage_limit_reached` with the reset
/// time in `apiErrorParams.rate_limit_info` (older versions: only the text, "... · resets 4:50pm").
fn claude_limit(v: &Value, ts: u64, at: u64) -> Option<LimitHit> {
    let text: String = v
        .pointer("/message/content")
        .and_then(Value::as_array)
        .map(|c| c.iter().filter_map(|x| x.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join(" "))
        .unwrap_or_default();
    let lower = text.to_ascii_lowercase();
    let api = v.get("apiError").and_then(Value::as_str) == Some("usage_limit_reached");
    let rate = v.get("error").and_then(Value::as_str) == Some("rate_limit") && (lower.contains("hit your") || lower.contains("limit reached"));
    if !api && !rate && !lower.contains("usage limit reached") {
        return None;
    }
    let info = v.pointer("/apiErrorParams/rate_limit_info").or_else(|| v.get("quotaLimits"));
    let secs = |x: &Value| x.as_u64().map(|s| if s < 10_000_000_000 { s * 1000 } else { s });
    // "Claude AI usage limit reached|1734567890"
    let piped = text.split('|').nth(1).and_then(|t| t.trim().parse::<u64>().ok()).map(|s| s * 1000);
    let kind = info
        .and_then(|i| i.get("rateLimitType"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| if lower.contains("week") { "seven_day".into() } else { "five_hour".into() });
    let until = info
        .and_then(|i| i.get("resetsAt"))
        .and_then(secs)
        .or(piped)
        .or_else(|| reset_from_text(&lower, ts))
        .filter(|u| *u > ts)
        .unwrap_or(if kind == "five_hour" { ts + BLOCK } else { ts + HOUR });
    let session = v.get("session_id").and_then(Value::as_str).map(str::to_string);
    Some(LimitHit { ts, until, kind, at, forked: false, session })
}

/// "... resets 4:50pm (Africa/Accra)" -> the next 4:50pm local time after `ts`.
fn reset_from_text(lower: &str, ts: u64) -> Option<u64> {
    let after = &lower[lower.find("resets ")? + 7..];
    let word: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == ':').collect();
    let (num, pm) = if let Some(n) = word.strip_suffix("pm") { (n, true) } else { (word.strip_suffix("am")?, false) };
    let (h, m) = match num.split_once(':') {
        Some((h, m)) => (h.parse::<u64>().ok()?, m.parse::<u64>().ok()?),
        None => (num.parse::<u64>().ok()?, 0),
    };
    if h == 0 || h > 12 || m > 59 {
        return None;
    }
    let h24 = (h % 12) + if pm { 12 } else { 0 };
    let mut t = local_midnight(ts) + h24 * HOUR + m * 60_000;
    while t <= ts {
        t += DAY;
    }
    Some(t)
}

/// What one file holds, after reading any new lines.
struct Indexed {
    msgs: Vec<Msg>,
    limits: Option<(u64, Vec<RateLimit>)>,
    limit: Option<LimitHit>,
}

/// Index `path` (new lines only) and hand back its messages, newest rate limits and limit hit.
fn indexed(path: &Path, kind: Kind) -> Indexed {
    let mut all = files().lock();
    let idx = all.entry(path.to_path_buf()).or_default();
    if let Err(e) = idx.refresh(path, kind) {
        if e.kind() == std::io::ErrorKind::NotFound {
            all.remove(path);
        }
        return Indexed { msgs: Vec::new(), limits: None, limit: None };
    }
    Indexed { msgs: idx.msgs.values().cloned().collect(), limits: idx.limits.clone(), limit: idx.limit.clone() }
}

/// Forget what was read from `path` (it was replaced, not appended to).
pub fn forget_file(path: &Path) {
    files().lock().remove(path);
}

// ---- copied transcripts ----

/// File -> byte ranges copied in from another account.
type Foreign = HashMap<PathBuf, Vec<(u64, u64)>>;

/// Byte ranges of files that were copied in from another account (moved sessions).
fn foreign() -> &'static Mutex<Foreign> {
    static F: OnceLock<Mutex<Foreign>> = OnceLock::new();
    F.get_or_init(|| {
        let map = std::fs::read_to_string(foreign_file()).ok().and_then(|t| serde_json::from_str::<Vec<(PathBuf, Vec<(u64, u64)>)>>(&t).ok()).unwrap_or_default();
        Mutex::new(map.into_iter().filter(|(p, _)| p.exists()).collect())
    })
}

fn foreign_file() -> PathBuf {
    crate::config::data_dir().join("usage-copies.json")
}

/// Record that bytes `from..to` of `path` were copied from another account's transcript, so
/// they keep counting for that account. Replaces what was recorded when `from` is 0.
pub fn mark_copied(path: &Path, from: u64, to: u64) {
    let mut f = foreign().lock();
    let ranges = f.entry(path.to_path_buf()).or_default();
    if from == 0 {
        ranges.clear();
    }
    if to > from {
        ranges.push((from, to));
    }
    let list: Vec<(&PathBuf, &Vec<(u64, u64)>)> = f.iter().collect();
    // (unit tests never touch the real data folder)
    if let (false, Ok(text)) = (cfg!(test), serde_json::to_string(&list)) {
        let _ = crate::config::write_atomic(&foreign_file(), text.as_bytes());
    }
    drop(f);
    forget_file(path);
}

fn is_foreign(path: &Path, at: u64) -> bool {
    foreign().lock().get(path).is_some_and(|r| r.iter().any(|(a, b)| at >= *a && at < *b))
}

/// `msgs` minus the lines that were copied in from another account.
fn own(path: &Path, msgs: Vec<Msg>) -> Vec<Msg> {
    let f = foreign().lock();
    match f.get(path) {
        Some(r) if !r.is_empty() => msgs.into_iter().filter(|m| !r.iter().any(|(a, b)| m.at >= *a && m.at < *b)).collect(),
        _ => msgs,
    }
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

/// One Claude session's transcript and its subagents'. A moved session is in several account
/// folders; the copy written to last is the live one. Also gives the index of its folder.
fn claude_session_files(dirs: &[PathBuf], session: &str) -> Option<(usize, Vec<PathBuf>)> {
    let name = format!("{session}.jsonl");
    let mut best: Option<(u64, usize, PathBuf)> = None;
    for (i, d) in dirs.iter().enumerate() {
        for proj in std::fs::read_dir(d.join("projects")).into_iter().flatten().flatten() {
            let main = proj.path().join(&name);
            if main.is_file() {
                let t = mtime(&main);
                if best.as_ref().is_none_or(|(bt, ..)| t > *bt) {
                    best = Some((t, i, proj.path()));
                }
            }
        }
    }
    let (_, i, proj) = best?;
    let mut out = vec![proj.join(&name)];
    jsonl_in(&proj.join(session).join("subagents"), 0, &mut out);
    Some((i, out))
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

fn codex_session_file(dirs: &[PathBuf], session: &str, since: u64) -> Option<(usize, PathBuf)> {
    dirs.iter()
        .enumerate()
        .flat_map(|(i, d)| codex_files(d, since).into_iter().map(move |p| (i, p)))
        .filter(|(_, p)| p.file_name().is_some_and(|n| n.to_string_lossy().contains(session)))
        .max_by_key(|(_, p)| mtime(p))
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
    /// Routing has this account marked as out of its plan limit until then (unix millis).
    pub limited_until: Option<u64>,
    /// The account new sessions use instead meanwhile.
    pub routed_to: Option<String>,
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
        let ix = indexed(&p, if tool == "codex" { Kind::Codex } else { Kind::Claude });
        msgs.extend(own(&p, ix.msgs).into_iter().filter(|m| m.ts >= since));
        if let Some(l) = ix.limits {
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
            "claude" => (claude_session_files(&claude_dirs, &session).map(|(_, f)| f).unwrap_or_default(), Kind::Claude),
            "codex" => (codex_session_file(&codex_dirs, &session, now.saturating_sub(30 * DAY)).map(|(_, f)| f).into_iter().collect(), Kind::Codex),
            _ => continue,
        };
        let mut t = Tokens::default();
        for p in paths {
            for m in indexed(&p, kind).msgs {
                t.add(&m);
            }
        }
        if t.messages > 0 {
            panes.insert(pane, t);
        }
    }
    let mut accounts: Vec<AccountUsage> = accounts.iter().filter(|a| a.3.is_dir()).map(|(tool, id, name, dir)| account_usage(tool, id, name, dir, now)).collect();
    for a in &mut accounts {
        if let Some((until, to)) = crate::routing::limited(app, &a.tool, &a.id) {
            a.limited_until = Some(until);
            a.routed_to = to;
        }
    }
    let s = Summary { panes, accounts, at: now };
    *guard = Some(s.clone());
    s
}

/// Drop the cached summary (routing changed), so the next look is current.
pub fn invalidate() {
    *cached_summary().lock() = None;
}

/// Where an agent session's transcript lives now: which account (index into
/// `accounts::account_dirs`), its files, and the newest limit hit in it.
pub struct SessionLoc {
    pub account: usize,
    pub files: Vec<PathBuf>,
    pub limit: Option<LimitHit>,
}

pub fn session_location(dirs: &[(String, String, String, PathBuf)], agent: &str, session: &str) -> Option<SessionLoc> {
    let of = |tool: &str| -> (Vec<usize>, Vec<PathBuf>) { dirs.iter().enumerate().filter(|(_, a)| a.0 == tool).map(|(i, a)| (i, a.3.clone())).unzip() };
    let (idx, paths, kind) = match agent {
        "claude" => {
            let (ix, ds) = of("claude");
            let (i, files) = claude_session_files(&ds, session)?;
            (ix[i], files, Kind::Claude)
        }
        "codex" => {
            let (ix, ds) = of("codex");
            let (i, file) = codex_session_file(&ds, session, now_ms().saturating_sub(30 * DAY))?;
            (ix[i], vec![file], Kind::Codex)
        }
        _ => return None,
    };
    // the main transcript says when the session ran into the limit
    let limit = paths.first().and_then(|p| indexed(p, kind).limit.filter(|l| !is_foreign(p, l.at)));
    Some(SessionLoc { account: idx, files: paths, limit })
}

/// Limit hits in an account's transcripts touched since `since` (the newest one per file,
/// sessions run outside Hivetty included). Reads what the indexer hasn't yet.
pub fn account_limits(tool: &str, dir: &Path, since: u64) -> Vec<LimitHit> {
    let (paths, kind) = if tool == "codex" { (codex_files(dir, since), Kind::Codex) } else { (claude_files(dir, since), Kind::Claude) };
    paths
        .into_iter()
        .filter_map(|p| {
            let mut hit = indexed(&p, kind).limit.filter(|l| !is_foreign(&p, l.at))?;
            hit.forked = is_forked(&p, hit.session.as_deref());
            Some(hit)
        })
        .collect()
}

/// Whether a line written by `session` got into `path` by forking that session. Subagent files
/// (`<session>/subagents/*.jsonl`) are named differently but belong to their session.
fn is_forked(path: &Path, session: Option<&str>) -> bool {
    session.is_some_and(|s| !path.components().any(|c| c.as_os_str().to_string_lossy().trim_end_matches(".jsonl") == s))
}

// ---- daily history ----

/// Days of transcripts read for history; older days come from the saved history only.
const HISTORY_SCAN_DAYS: u64 = 35;
/// Days kept in the saved history.
const HISTORY_KEEP_DAYS: usize = 400;

#[derive(Serialize, Clone, Default)]
pub struct DayUsage {
    /// Local date, "2026-12-19".
    pub date: String,
    /// Local midnight that day began (unix millis).
    pub start: u64,
    /// "tool:id" -> totals that day.
    pub accounts: BTreeMap<String, Tokens>,
}

#[derive(Serialize, Clone)]
pub struct HistoryAccount {
    /// "tool:id"
    pub key: String,
    pub tool: String,
    pub id: String,
    pub name: String,
}

#[derive(Serialize, Clone, Default)]
pub struct History {
    /// Oldest first, one entry per day (days without use included), ending today.
    pub days: Vec<DayUsage>,
    pub accounts: Vec<HistoryAccount>,
    pub at: u64,
}

#[derive(Serialize, Deserialize, Default)]
struct SavedHistory {
    /// date -> "tool:id" -> totals
    days: BTreeMap<String, BTreeMap<String, Tokens>>,
    /// "tool:id" -> display name, for accounts that were removed since
    #[serde(default)]
    names: BTreeMap<String, String>,
}

fn history_file() -> PathBuf {
    crate::config::data_dir().join("usage-history.json")
}

/// Days since 1970-01-01 -> (year, month, day) (Howard Hinnant's civil_from_days).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Local date of a local midnight.
fn date_of(midnight: u64, offset_ms: i64) -> String {
    let days = (midnight as i64 + offset_ms).div_euclid(DAY as i64);
    let (y, m, d) = civil(days);
    format!("{y:04}-{m:02}-{d:02}")
}

fn cached_history() -> &'static Mutex<Option<History>> {
    static H: OnceLock<Mutex<Option<History>>> = OnceLock::new();
    H.get_or_init(Default::default)
}

/// Tokens per account per local day for the last `days` days (today included).
pub fn history(app: &AppHandle, days: u32) -> History {
    let days = days.clamp(1, HISTORY_KEEP_DAYS as u32) as u64;
    let now = now_ms();
    let cache = cached_history();
    let mut guard = cache.lock();
    let full = match guard.as_ref().filter(|h| now.saturating_sub(h.at) < 30_000) {
        Some(h) => h.clone(),
        None => {
            let h = build_history(app, now);
            *guard = Some(h.clone());
            h
        }
    };
    drop(guard);
    let skip = full.days.len().saturating_sub(days as usize);
    History { days: full.days[skip..].to_vec(), ..full }
}

fn build_history(app: &AppHandle, now: u64) -> History {
    let offset = local_offset_ms();
    let today = local_midnight(now);
    let scan_from = today.saturating_sub((HISTORY_SCAN_DAYS - 1) * DAY);
    let accounts = crate::accounts::account_dirs(app);
    // computed from the transcripts still on disk
    let mut computed: BTreeMap<String, BTreeMap<String, Tokens>> = BTreeMap::new();
    for (tool, id, _, dir) in accounts.iter().filter(|a| a.3.is_dir()) {
        let key = format!("{tool}:{id}");
        let kind = if tool == "codex" { Kind::Codex } else { Kind::Claude };
        let paths = if tool == "codex" { codex_files(dir, scan_from) } else { claude_files(dir, scan_from) };
        for p in paths {
            for m in own(&p, indexed(&p, kind).msgs) {
                if m.ts < scan_from {
                    continue;
                }
                let date = date_of(local_midnight(m.ts), offset);
                computed.entry(date).or_default().entry(key.clone()).or_default().add(&m);
            }
        }
    }
    // merged with the saved history: a day counts what the transcripts show, unless they were
    // cleaned up since and the saved day saw more
    let mut saved: SavedHistory = std::fs::read_to_string(history_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    for (date, accts) in computed {
        let day = saved.days.entry(date).or_default();
        for (key, t) in accts {
            let keep_saved = day.get(&key).is_some_and(|s| s.messages > t.messages);
            if !keep_saved {
                day.insert(key, t);
            }
        }
    }
    for (tool, id, name, _) in &accounts {
        saved.names.insert(format!("{tool}:{id}"), name.clone());
    }
    while saved.days.len() > HISTORY_KEEP_DAYS {
        let first = saved.days.keys().next().cloned().unwrap_or_default();
        saved.days.remove(&first);
    }
    if let Ok(text) = serde_json::to_string(&saved) {
        let _ = crate::config::write_atomic(&history_file(), text.as_bytes());
    }
    // one entry per day, oldest first
    let mut out = Vec::new();
    let mut start = today.saturating_sub((HISTORY_KEEP_DAYS as u64 - 1) * DAY);
    let first_saved = saved.days.keys().next().cloned();
    while start <= today {
        let date = date_of(start, offset);
        if first_saved.as_ref().is_some_and(|f| &date >= f) || start >= today.saturating_sub(29 * DAY) {
            let accounts = saved.days.get(&date).cloned().unwrap_or_default();
            out.push(DayUsage { date, start, accounts });
        }
        start += DAY;
    }
    let used: std::collections::BTreeSet<&String> = out.iter().flat_map(|d| d.accounts.keys()).collect();
    let mut list: Vec<HistoryAccount> = accounts
        .iter()
        .map(|(tool, id, name, _)| HistoryAccount { key: format!("{tool}:{id}"), tool: tool.clone(), id: id.clone(), name: name.clone() })
        .collect();
    for key in used {
        if !list.iter().any(|a| &a.key == key) {
            let (tool, id) = key.split_once(':').unwrap_or(("claude", key));
            let name = saved.names.get(key).cloned().unwrap_or_else(|| id.to_string());
            list.push(HistoryAccount { key: key.clone(), tool: tool.into(), id: id.into(), name });
        }
    }
    History { days: out, accounts: list, at: now }
}

/// Warm the index in the background at startup, so the first look at the board is quick.
pub fn warm(app: AppHandle) {
    std::thread::Builder::new()
        .name("usage-index".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(5));
            summary(&app);
            history(&app, 30);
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
        assert_eq!(price("claude-opus-5-6"), Some((4.0, 20.0, 0.20)));
        assert_eq!(price("claude-sonnet-5-6"), Some((2.0, 10.0, 0.10)));
        assert_eq!(price("claude-opus-5-5"), Some((4.0, 20.0, 0.20)));
        assert_eq!(price("claude-opus-5"), Some((5.0, 25.0, 0.50)));
        assert_eq!(price("claude-opus-4-1-20250805"), Some((15.0, 75.0, 1.50)));
        assert_eq!(price("claude-sonnet-4-5-20250929"), Some((3.0, 15.0, 0.30)));
        assert_eq!(price("claude-haiku-4-5"), Some((1.0, 5.0, 0.10)));
        assert_eq!(price("gpt-5"), None);
        // 1M input + 1M 5m-cache writes on Opus 5.5 = $4 + $5
        assert!((cost("claude-opus-5-5", false, 1_000_000, 0, 1_000_000, 0, 0).unwrap() - 9.0).abs() < 1e-9);
    }

    #[test]
    fn fast_mode_and_long_haiku_prompts_cost_more() {
        let near = |a: Option<f64>, b: f64| assert!((a.unwrap() - b).abs() < 1e-9, "{a:?} != {b}");
        // fast mode doubles everything, cache reads included; models without it are unaffected
        near(cost("claude-opus-5-6", true, 1_000_000, 1_000_000, 0, 0, 1_000_000), 48.4);
        near(cost("claude-sonnet-5-6", true, 1_000_000, 0, 0, 0, 0), 2.0);
        // Haiku 5.5: the whole prompt counts towards the threshold, cache reads included
        near(cost("claude-haiku-5-5", false, 0, 1_000_000, 0, 0, 100_000), 0.501);
        near(cost("claude-haiku-5-5", false, 100_000, 1_000_000, 0, 0, 100_000), 2.555);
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
    fn claude_limit_message() {
        // the shape Claude Code writes (trimmed)
        let line = json!({"type":"assistant","timestamp":"2026-11-27T14:53:42.532Z","message":{"id":"x","model":"<synthetic>","usage":{"input_tokens":0,"output_tokens":0},"content":[{"type":"text","text":"You've hit your 5-hour limit · resets 4:50pm (Africa/Accra)"}]},"error":"rate_limit","isApiErrorMessage":true,"apiError":"usage_limit_reached","apiErrorParams":{"rate_limit_info":{"status":"rejected","resetsAt":1795798200u64,"rateLimitType":"five_hour"}}}).to_string();
        let mut idx = FileIndex::default();
        idx.claude_line(line.as_bytes(), 7);
        let l = idx.limit.clone().unwrap();
        assert_eq!((l.until, l.kind.as_str(), l.at), (1_795_798_200_000, "five_hour", 7));
        assert!(idx.msgs.is_empty(), "a limit message is not usage");
        // a connection error is not a limit
        let err = json!({"type":"assistant","timestamp":"2026-11-27T14:53:42Z","message":{"model":"<synthetic>","usage":{},"content":[{"type":"text","text":"API Error: Connection lost"}]},"error":"server_error","isApiErrorMessage":true}).to_string();
        let mut idx = FileIndex::default();
        idx.claude_line(err.as_bytes(), 0);
        assert!(idx.limit.is_none());
    }

    #[test]
    fn reset_time_from_text() {
        let ts = parse_ts("2026-11-27T14:53:42Z").unwrap();
        let want = |h: u64, m: u64| {
            let mut t = local_midnight(ts) + h * HOUR + m * 60_000;
            while t <= ts {
                t += DAY;
            }
            t
        };
        assert_eq!(reset_from_text("you've hit your 5-hour limit · resets 4:50pm (africa/accra)", ts), Some(want(16, 50)));
        assert_eq!(reset_from_text("resets 12am", ts), Some(want(0, 0)));
        assert_eq!(reset_from_text("resets soon", ts), None);
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(date_of(1_797_465_600_000, 0), "2026-12-17");
        assert_eq!(date_of(1_797_465_600_000 - 3_600_000, 3_600_000), "2026-12-17");
        assert_eq!(civil(19_782), (2024, 2, 29));
    }

    #[test]
    fn codex_full_window_is_a_limit() {
        let mut idx = FileIndex::default();
        let ev = json!({"timestamp":"2026-12-17T10:00:00Z","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"primary":{"used_percent":100.0,"window_minutes":300,"resets_in_seconds":600}}}}).to_string();
        idx.codex_line(ev.as_bytes(), 0);
        let l = idx.limit.clone().unwrap();
        assert_eq!((l.until, l.kind.as_str()), (1_797_501_600_000 + 600_000, "5h"));
    }

    #[test]
    fn five_hour_blocks() {
        let m = |ts| Msg { ts, at: 0, input: 1, output: 0, cw5: 0, cw1h: 0, cr: 0, cost: None };
        let t0 = 1_797_501_600_000 + 20 * 60_000; // 10:20
        let msgs = vec![m(t0), m(t0 + 2 * HOUR), m(t0 + 6 * HOUR)];
        // the third message started a new block at 16:00
        assert_eq!(current_block(&msgs, t0 + 6 * HOUR + 1), Some(t0 - 20 * 60_000 + 6 * HOUR));
        assert_eq!(current_block(&msgs[..2], t0 + 2 * HOUR), Some(t0 - 20 * 60_000));
        assert_eq!(current_block(&msgs[..2], t0 + 5 * HOUR), None);
    }
}
