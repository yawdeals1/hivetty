//! Masks secrets in a recording while it is made, so they never reach the file.
//!
//! Terminal output is a stream of text mixed with cursor moves, and a secret can arrive one
//! character at a time (typed) or be redrawn in pieces. So text is judged a *run* at a time (the
//! characters written without the cursor jumping), together with what the screen shows before
//! and after it on that line, and a run is only written out once it has ended. Masked characters
//! become `*`, one for one, which keeps the layout.
//!
//! Best effort, like the saved scrollback: a secret wrapped inside a box drawn by a program, or
//! one that doesn't look like a secret, is not recognized.

use hivetty_core::redact::{redact, spans};

/// A run longer than this is judged as it is (output without any line breaks).
const MAX_RUN: usize = 64 * 1024;

pub struct Event {
    pub t: f64,
    pub code: &'static str,
    pub data: String,
}

pub struct Redactor {
    screen: vt100::Parser,
    /// Written, but possibly part of the open run.
    events: Vec<Event>,
    /// The open run: event index, byte offset in it, character.
    run: Vec<(usize, usize, char)>,
    /// What the line showed before the run.
    before: String,
    /// An escape sequence cut off by the end of a chunk.
    partial: String,
    /// The last run filled the line; a line break continues it.
    edge: bool,
    /// Inside a private key block.
    pem: bool,
}

/// Length of the escape sequence at the start of `s` (which starts with ESC), or None if it isn't
/// complete yet.
fn escape_len(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    match *b.get(1)? {
        b'[' => b[2..].iter().position(|c| (0x40..=0x7e).contains(c)).map(|i| i + 3),
        b']' | b'P' | b'_' | b'^' | b'X' => {
            let mut i = 2;
            while i < b.len() {
                match b[i] {
                    0x07 if b[1] == b']' => return Some(i + 1),
                    0x1b if b.get(i + 1) == Some(&b'\\') => return Some(i + 2),
                    0x1b if i + 1 < b.len() => return Some(i), // aborted by another sequence
                    _ => i += 1,
                }
            }
            None
        }
        0x20..=0x2f => b[2..].iter().position(|c| (0x30..=0x7e).contains(c)).map(|i| i + 3),
        c if c < 0x80 => Some(2),
        _ => Some(1),
    }
}

/// Sequences that never move the cursor.
fn stays(seq: &str) -> bool {
    match seq.as_bytes().get(1) {
        Some(b'[') => matches!(seq.as_bytes().last(), Some(b'm' | b'q' | b't' | b'n' | b'c')) || (seq.starts_with("\x1b[?25") && seq.len() == 6),
        Some(b']') => true,
        _ => false,
    }
}

/// What to record for a sequence: titles and links are text too, and a clipboard write is
/// nobody's business.
fn clean(seq: &str) -> String {
    if seq.starts_with("\x1b]52;") {
        String::new()
    } else if seq.starts_with("\x1b]") && !seq.starts_with("\x1b]1337;") {
        redact(seq)
    } else {
        seq.to_string()
    }
}

impl Redactor {
    pub fn new(cols: u16, rows: u16) -> Self {
        Redactor { screen: vt100::Parser::new(rows.max(2), cols.max(2), 0), events: Vec::new(), run: Vec::new(), before: String::new(), partial: String::new(), edge: false, pem: false }
    }

    /// The logical line left of the cursor, wrapped lines included.
    fn left(&self) -> String {
        let s = self.screen.screen();
        let (row, col) = s.cursor_position();
        let mut top = row;
        while top > 0 && s.row_wrapped(top - 1) {
            top -= 1;
        }
        s.contents_between(top, 0, row, col)
    }

    fn right(&self) -> String {
        let s = self.screen.screen();
        let (row, col) = s.cursor_position();
        let cols = s.size().1;
        if col >= cols {
            return String::new();
        }
        s.contents_between(row, col, row, cols)
    }

    /// End the open run: mask what is secret in it.
    fn end_run(&mut self, after: &str) {
        self.edge = false;
        let run = std::mem::take(&mut self.run);
        let before = std::mem::take(&mut self.before);
        if run.is_empty() {
            return;
        }
        let text: String = run.iter().map(|r| r.2).collect();
        let line = format!("{before}{text}{after}");
        let mut masked = spans(&line);
        let trimmed = text.trim();
        if text.contains("-----BEGIN") && text.contains("PRIVATE KEY") {
            self.pem = true;
        } else if self.pem && !trimmed.is_empty() {
            if trimmed.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b)) || trimmed.starts_with("Proc-Type:") || trimmed.starts_with("DEK-Info:") {
                masked = vec![0..line.len()];
            } else {
                self.pem = false;
            }
        }
        if masked.is_empty() {
            return;
        }
        let mut at = before.len();
        let mut hits = Vec::new();
        for (ev, off, c) in run {
            if masked.iter().any(|m| m.contains(&at)) {
                hits.push((ev, off, c));
            }
            at += c.len_utf8();
        }
        for (ev, off, c) in hits.into_iter().rev() {
            self.events[ev].data.replace_range(off..off + c.len_utf8(), "*");
        }
    }

    /// Take output that arrived at time `t`. Returns the events that are safe to write.
    pub fn output(&mut self, t: f64, chunk: &str) -> Vec<Event> {
        let text = std::mem::take(&mut self.partial) + chunk;
        let ev = self.events.len();
        self.events.push(Event { t, code: "o", data: String::with_capacity(text.len()) });
        let mut rest = text.as_str();
        while let Some(c) = rest.chars().next() {
            if !c.is_control() {
                let n = rest.find(char::is_control).unwrap_or(rest.len());
                if self.run.is_empty() {
                    self.before = self.left();
                }
                self.edge = false;
                for (i, c) in rest[..n].char_indices() {
                    self.run.push((ev, self.events[ev].data.len() + i, c));
                }
                self.events[ev].data.push_str(&rest[..n]);
                self.screen.process(&rest.as_bytes()[..n]);
                rest = &rest[n..];
                if self.run.len() > MAX_RUN {
                    self.end_run("");
                }
                continue;
            }
            let n = if c == '\x1b' {
                match escape_len(rest) {
                    Some(n) => n,
                    None if rest.len() < 16 << 20 => {
                        self.partial = rest.to_string();
                        break;
                    }
                    None => rest.len(),
                }
            } else {
                c.len_utf8()
            };
            let seq = &rest[..n];
            if self.run.is_empty() || stays(seq) {
                self.screen.process(seq.as_bytes());
            } else {
                let after = self.right();
                let (cols, from) = (self.screen.screen().size().1, self.screen.screen().cursor_position());
                self.screen.process(seq.as_bytes());
                let to = self.screen.screen().cursor_position();
                let wraps = (self.edge || from.1 >= cols) && to.1 == 0;
                if wraps {
                    self.edge = true;
                } else if from != to || matches!(c, '\n' | '\r') {
                    self.end_run(&after);
                }
            }
            self.events[ev].data.push_str(&clean(seq));
            rest = &rest[n..];
        }
        self.ready()
    }

    pub fn resize(&mut self, t: f64, cols: u16, rows: u16) -> Vec<Event> {
        let after = self.right();
        self.end_run(&after);
        self.screen.screen_mut().set_size(rows.max(2), cols.max(2));
        self.events.push(Event { t, code: "r", data: format!("{cols}x{rows}") });
        self.ready()
    }

    /// Everything left, at the end of the recording.
    pub fn finish(&mut self) -> Vec<Event> {
        let after = self.right();
        self.end_run(&after);
        self.ready()
    }

    /// Events before the open run. Later ones may still change.
    fn ready(&mut self) -> Vec<Event> {
        let keep = self.run.first().map_or(self.events.len(), |r| r.0);
        for r in &mut self.run {
            r.0 -= keep;
        }
        self.events.drain(..keep).filter(|e| !e.data.is_empty()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Record `chunks`; returns the raw output and what a viewer sees at the end.
    fn record(cols: u16, chunks: &[&str]) -> (String, String) {
        let mut r = Redactor::new(cols, 24);
        let mut ev = Vec::new();
        for (i, c) in chunks.iter().enumerate() {
            ev.extend(r.output(i as f64, c));
        }
        ev.extend(r.finish());
        assert!(ev.windows(2).all(|w| w[0].t <= w[1].t));
        let raw: String = ev.iter().map(|e| e.data.as_str()).collect();
        let mut p = vt100::Parser::new(24, cols, 0);
        p.process(raw.as_bytes());
        (raw, p.screen().contents())
    }

    #[test]
    fn harmless_output_is_unchanged() {
        let chunks = ["PS C:\\> \x1b[93mcargo\x1b[0m test\r\n", "\x1b[2J\x1b[3;5Hhello \u{1f41d}\x1b[K\r\n", "\x1bPq#0~\x1b\\", "\x1b]0;title\x07done"];
        assert_eq!(record(80, &chunks).0, chunks.concat());
    }

    #[test]
    fn secrets_are_masked_in_place() {
        let (raw, screen) = record(80, &["export GITHUB_TOKEN=abc123; ls\r\nnext"]);
        assert!(!raw.contains("abc123"));
        assert_eq!(screen, "export GITHUB_TOKEN=******* ls\nnext".replace("******* ls", "******* ls"));
    }

    #[test]
    fn typed_one_key_at_a_time_with_colors() {
        let keys: Vec<String> = "$env:API_KEY=\"hunter2\"".chars().map(|c| format!("\x1b[?25l\x1b[93m{c}\x1b[0m\x1b[?25h")).collect();
        let mut chunks: Vec<&str> = vec!["PS> "];
        chunks.extend(keys.iter().map(String::as_str));
        chunks.push("\r\n");
        let (_, screen) = record(80, &chunks);
        assert_eq!(screen, "PS> $env:API_KEY=*********");
    }

    /// PowerShell redraws the whole line, colored, at every key; no frame may show the value.
    #[test]
    fn redrawn_at_every_key() {
        let line = "$env:API_KEY='hunter2'";
        let frames: Vec<String> = (1..=line.len()).map(|n| format!("\x1b[?25l\x1b[92m\x1b[2;5H{}\x1b[36m\x1b[?25h", &line[..n])).collect();
        let (raw, _) = record(80, &frames.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(!raw.contains("'h") && raw.contains("API_KEY=*********"), "{raw}");
    }

    #[test]
    fn repainted_in_pieces() {
        // the line is redrawn from the middle of the value, then from its start
        let (_, screen) = record(80, &["PASSWORD=hunter2", "\x1b[1;13Hter2\x1b[1;30H!", "\x1b[1;10Hhun\r\n"]);
        assert!(!screen.contains("hun") && !screen.contains("ter2"), "{screen}");
        assert!(screen.contains("PASSWORD=*******"));
    }

    #[test]
    fn split_between_chunks_and_lines() {
        let tok = format!("ghp_{}", "a1B2".repeat(9));
        // wrapped at the right edge, both by the terminal and by the program
        for sep in ["", "\r\n"] {
            let (a, b) = tok.split_at(16);
            let (_, screen) = record(20, &["key ", a, sep, b, "\r\nend"]);
            assert!(!screen.contains("a1B2") && screen.contains("end"), "{screen}");
        }
        // an escape sequence cut in half stays intact
        assert_eq!(record(80, &["a\x1b[3", "1mb\x1b]0;t", "itle\x07c"]).0, "a\x1b[31mb\x1b]0;title\x07c");
    }

    #[test]
    fn keys_titles_and_clipboard() {
        let pem = "-----BEGIN RSA PRIVATE KEY-----\r\nMIIEabc\r\nZZZZ==\r\n-----END RSA PRIVATE KEY-----\r\nafter ok\r\n";
        let (raw, screen) = record(80, &[pem]);
        assert!(!raw.contains("MIIE") && !raw.contains("ZZZZ") && screen.contains("after ok"), "{screen}");
        let (raw, _) = record(80, &["\x1b]0;X_TOKEN=abc123\x07\x1b]52;c;c2VjcmV0\x07x"]);
        assert!(!raw.contains("abc123") && !raw.contains("c2VjcmV0") && raw.ends_with('x'), "{raw:?}");
    }

    #[test]
    fn finished_lines_are_written_at_once() {
        let mut r = Redactor::new(80, 24);
        assert_eq!(r.output(0.0, "one\r\n").len(), 1);
        assert_eq!(r.output(1.0, "TOKEN=").len(), 0); // may still turn out to be secret
        assert_eq!(r.output(2.0, "x\r\n").len(), 2);
    }
}
