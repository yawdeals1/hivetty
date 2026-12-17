//! The diff review pane: a repository's working-tree changes (unstaged, staged and untracked)
//! as files and hunks, with stage / unstage / revert per hunk or file, and a lines-of-code count
//! for the project.
//!
//! Hunk actions name the hunk by index plus the signature of the diff the UI was showing; if
//! the diff changed since (the agent kept editing), the action is refused rather than applied to
//! the wrong lines.

use crate::worktree::git;
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Untracked files bigger than this are listed without content.
const MAX_UNTRACKED: u64 = 256 * 1024;
const MAX_UNTRACKED_FILES: usize = 200;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Hunk {
    /// "@@ -1,4 +1,5 @@ fn main"
    pub header: String,
    pub old_start: u32,
    pub new_start: u32,
    /// Raw lines with their ' ', '+', '-' or '\' prefix.
    pub lines: Vec<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FileDiff {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    /// modified | added | deleted | renamed | untracked
    pub status: String,
    pub binary: bool,
    pub additions: u32,
    pub deletions: u32,
    pub hunks: Vec<Hunk>,
    /// The file's patch header (diff --git ... up to the first @@), for building hunk patches.
    #[serde(skip)]
    header: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct Diff {
    pub root: String,
    pub branch: String,
    /// Changes the diff; the UI sends it back with hunk actions.
    pub sig: String,
    pub unstaged: Vec<FileDiff>,
    pub staged: Vec<FileDiff>,
    pub untracked: Vec<FileDiff>,
}

fn git_raw(dir: &Path, args: &[&str]) -> anyhow::Result<Vec<u8>> {
    let out = Command::new("git").args(args).current_dir(dir).creation_flags(CREATE_NO_WINDOW).output()?;
    if !out.status.success() {
        anyhow::bail!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(out.stdout)
}

/// Undo git's C-style quoting of a path ("a\tb" -> a<TAB>b, octal escapes for UTF-8 bytes).
fn unquote(s: &str) -> String {
    let Some(inner) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else { return s.to_string() };
    let b = inner.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() {
            i += 1;
            match b[i] {
                b'n' => out.push(b'\n'),
                b't' => out.push(b'\t'),
                b'"' => out.push(b'"'),
                b'\\' => out.push(b'\\'),
                c if c.is_ascii_digit() && i + 2 < b.len() => {
                    if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i..i + 3]).unwrap_or("0"), 8) {
                        out.push(v);
                    }
                    i += 2;
                }
                c => out.push(c),
            }
        } else {
            out.push(b[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn strip_ab(p: &str) -> String {
    let p = unquote(p.trim_end_matches('\t'));
    p.strip_prefix("a/").or_else(|| p.strip_prefix("b/")).map(str::to_string).unwrap_or(p)
}

fn hunk_starts(h: &str) -> (u32, u32) {
    // @@ -a[,b] +c[,d] @@
    let mut it = h.split_whitespace().skip(1);
    let num = |t: Option<&str>| t.and_then(|t| t[1..].split(',').next()?.parse().ok()).unwrap_or(0);
    let old = num(it.next());
    let new = num(it.next());
    (old, new)
}

/// Parse `git diff` output into files and hunks.
pub fn parse(text: &str) -> Vec<FileDiff> {
    let mut files: Vec<FileDiff> = Vec::new();
    let mut in_header = false;
    for line in text.split('\n') {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            // best guess for the path; replaced by ---/+++ or rename lines when present
            let guess = rest.rsplit(" b/").next().map(unquote).unwrap_or_default();
            files.push(FileDiff { path: guess, old_path: None, status: "modified".into(), binary: false, additions: 0, deletions: 0, hunks: Vec::new(), header: format!("{line}\n") });
            in_header = true;
            continue;
        }
        let Some(f) = files.last_mut() else { continue };
        if in_header {
            if line.starts_with("@@") {
                in_header = false;
            } else {
                f.header.push_str(line);
                f.header.push('\n');
                if line.starts_with("new file mode") {
                    f.status = "added".into();
                } else if line.starts_with("deleted file mode") {
                    f.status = "deleted".into();
                } else if let Some(p) = line.strip_prefix("rename from ") {
                    f.old_path = Some(unquote(p));
                    f.status = "renamed".into();
                } else if let Some(p) = line.strip_prefix("rename to ") {
                    f.path = unquote(p);
                } else if line.starts_with("Binary files") || line.starts_with("GIT binary patch") {
                    f.binary = true;
                } else if let Some(p) = line.strip_prefix("+++ ") {
                    if p != "/dev/null" {
                        f.path = strip_ab(p);
                    }
                } else if let Some(p) = line.strip_prefix("--- ") {
                    if p != "/dev/null" && f.status == "deleted" {
                        f.path = strip_ab(p);
                    }
                }
                continue;
            }
        }
        if line.starts_with("@@") {
            let (old_start, new_start) = hunk_starts(line);
            f.hunks.push(Hunk { header: line.to_string(), old_start, new_start, lines: Vec::new() });
        } else if let Some(h) = f.hunks.last_mut() {
            if line.is_empty() {
                // the final newline of the output; an empty context line is " "
                continue;
            }
            match line.as_bytes()[0] {
                b'+' => f.additions += 1,
                b'-' => f.deletions += 1,
                _ => {}
            }
            h.lines.push(line.to_string());
        }
    }
    files
}

fn is_text(bytes: &[u8]) -> bool {
    !bytes.iter().take(8000).any(|&b| b == 0)
}

fn untracked(root: &Path) -> anyhow::Result<(Vec<FileDiff>, String)> {
    let out = git_raw(root, &["-c", "core.quotepath=off", "ls-files", "--others", "--exclude-standard", "-z"])?;
    let mut sig = String::new();
    let mut files = Vec::new();
    for rel in String::from_utf8_lossy(&out).split('\0').filter(|s| !s.is_empty()).take(MAX_UNTRACKED_FILES) {
        let p = root.join(rel);
        let md = std::fs::metadata(&p).ok();
        let (len, mtime) = md.as_ref().map(|m| (m.len(), m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis()).unwrap_or(0))).unwrap_or((0, 0));
        sig.push_str(&format!("{rel}:{len}:{mtime};"));
        let mut f = FileDiff { path: rel.to_string(), old_path: None, status: "untracked".into(), binary: false, additions: 0, deletions: 0, hunks: Vec::new(), header: String::new() };
        if len <= MAX_UNTRACKED {
            match std::fs::read(&p) {
                Ok(b) if is_text(&b) => {
                    let text = String::from_utf8_lossy(&b);
                    let lines: Vec<String> = text.lines().map(|l| format!("+{l}")).collect();
                    f.additions = lines.len() as u32;
                    if !lines.is_empty() {
                        f.hunks.push(Hunk { header: format!("@@ -0,0 +1,{} @@", lines.len()), old_start: 0, new_start: 1, lines });
                    }
                }
                Ok(_) => f.binary = true,
                Err(_) => {}
            }
        } else {
            f.binary = !std::fs::read(&p).map(|b| is_text(&b[..b.len().min(8000)])).unwrap_or(true);
        }
        files.push(f);
    }
    Ok((files, sig))
}

const DIFF_ARGS: &[&str] = &["-c", "core.quotepath=off", "-c", "core.safecrlf=false", "diff", "--no-color", "--no-ext-diff", "--find-renames", "-U3"];

pub fn diff(root: &str) -> anyhow::Result<Diff> {
    let dir = PathBuf::from(root);
    let top = git(&dir, &["rev-parse", "--show-toplevel"])?.replace('/', "\\");
    let top = PathBuf::from(top);
    let branch = git(&top, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_else(|_| "HEAD".into());
    let unstaged = String::from_utf8_lossy(&git_raw(&top, DIFF_ARGS)?).into_owned();
    let mut staged_args = DIFF_ARGS.to_vec();
    staged_args.push("--cached");
    // a repository without commits has nothing to compare the index with
    let staged = git_raw(&top, &staged_args).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let (untracked, usig) = untracked(&top)?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (&unstaged, &staged, &usig, &branch).hash(&mut h);
    Ok(Diff { root: top.display().to_string(), branch, sig: format!("{:016x}", h.finish()), unstaged: parse(&unstaged), staged: parse(&staged), untracked })
}

fn apply(root: &Path, patch: &str, args: &[&str]) -> anyhow::Result<()> {
    let mut cmd = Command::new("git");
    cmd.args(["apply", "--whitespace=nowarn", "--recount"]).args(args).arg("-").current_dir(root).creation_flags(CREATE_NO_WINDOW).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    child.stdin.take().expect("piped").write_all(patch.as_bytes())?;
    let out = child.wait_with_output()?;
    if !out.status.success() {
        anyhow::bail!("git apply: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

/// The patch for one hunk of a file (its own header, then the hunk).
fn hunk_patch(f: &FileDiff, h: &Hunk) -> String {
    let mut p = f.header.clone();
    p.push_str(&h.header);
    p.push('\n');
    for l in &h.lines {
        p.push_str(l);
        p.push('\n');
    }
    p
}

/// `section`: "unstaged" | "staged" | "untracked". `action`: stage | unstage | revert.
/// `hunk`: index in the file, or None for the whole file.
pub fn act(root: &str, sig: &str, section: &str, path: &str, hunk: Option<usize>, action: &str) -> anyhow::Result<()> {
    let d = diff(root)?;
    if d.sig != sig {
        anyhow::bail!("the changes moved on since this was shown; look again and retry");
    }
    let top = PathBuf::from(&d.root);
    let list = match section {
        "unstaged" => &d.unstaged,
        "staged" => &d.staged,
        "untracked" => &d.untracked,
        _ => anyhow::bail!("unknown section {section}"),
    };
    let f = list.iter().find(|f| f.path == path).ok_or_else(|| anyhow::anyhow!("{path} has no changes there anymore"))?;
    match (section, action, hunk) {
        ("untracked", "stage", _) => git(&top, &["add", "--", path]).map(|_| ()),
        ("unstaged", "stage", None) => git(&top, &["add", "-A", "--", path]).map(|_| ()),
        ("staged", "unstage", None) => {
            let mut args = vec!["restore", "--staged", "--", path];
            if let Some(old) = f.old_path.as_deref() {
                args.push(old);
            }
            git(&top, &args).map(|_| ())
        }
        ("unstaged", "revert", None) if f.status != "added" => git(&top, &["restore", "--", path]).map(|_| ()),
        (_, _, Some(i)) => {
            let h = f.hunks.get(i).ok_or_else(|| anyhow::anyhow!("no hunk {i}"))?;
            if f.binary {
                anyhow::bail!("binary files can only be staged whole");
            }
            let patch = hunk_patch(f, h);
            match (section, action) {
                ("unstaged", "stage") => apply(&top, &patch, &["--cached"]),
                ("staged", "unstage") => apply(&top, &patch, &["--cached", "-R"]),
                ("unstaged", "revert") => apply(&top, &patch, &["-R"]),
                _ => anyhow::bail!("can't {action} a {section} hunk"),
            }
        }
        _ => anyhow::bail!("can't {action} that"),
    }
}

// ---------- lines of code ----------

#[derive(Serialize, Clone, Debug, Default)]
pub struct Loc {
    pub root: String,
    /// Non-blank lines in source files.
    pub total: u64,
    pub files: u64,
    /// (language, lines, files), biggest first
    pub languages: Vec<(String, u64, u64)>,
}

fn language(path: &str) -> Option<&'static str> {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_ascii_lowercase();
    // generated / vendored files that would swamp the count
    if matches!(name.as_str(), "package-lock.json" | "pnpm-lock.yaml" | "yarn.lock" | "cargo.lock" | "poetry.lock" | "composer.lock" | "go.sum" | "gemfile.lock") || name.ends_with(".min.js") || name.ends_with(".min.css") {
        return None;
    }
    if name == "dockerfile" {
        return Some("Dockerfile");
    }
    if name == "makefile" {
        return Some("Makefile");
    }
    let ext = name.rsplit_once('.')?.1;
    Some(match ext {
        "rs" => "Rust",
        "ts" | "tsx" | "mts" | "cts" => "TypeScript",
        "js" | "jsx" | "mjs" | "cjs" => "JavaScript",
        "py" | "pyi" => "Python",
        "go" => "Go",
        "java" => "Java",
        "kt" | "kts" => "Kotlin",
        "swift" => "Swift",
        "c" | "h" => "C",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => "C++",
        "cs" => "C#",
        "fs" | "fsx" => "F#",
        "rb" => "Ruby",
        "php" => "PHP",
        "scala" => "Scala",
        "dart" => "Dart",
        "lua" => "Lua",
        "zig" => "Zig",
        "ex" | "exs" => "Elixir",
        "erl" => "Erlang",
        "hs" => "Haskell",
        "ml" | "mli" => "OCaml",
        "clj" | "cljs" => "Clojure",
        "r" => "R",
        "jl" => "Julia",
        "vue" => "Vue",
        "svelte" => "Svelte",
        "astro" => "Astro",
        "html" | "htm" => "HTML",
        "css" => "CSS",
        "scss" | "sass" | "less" => "SCSS",
        "sql" => "SQL",
        "sh" | "bash" | "zsh" => "Shell",
        "ps1" | "psm1" | "psd1" => "PowerShell",
        "bat" | "cmd" => "Batch",
        "nsh" | "nsi" => "NSIS",
        "proto" => "Protobuf",
        "graphql" | "gql" => "GraphQL",
        "tf" => "Terraform",
        "sol" => "Solidity",
        "md" | "mdx" => "Markdown",
        "json" | "jsonc" => "JSON",
        "yaml" | "yml" => "YAML",
        "toml" => "TOML",
        "xml" | "xaml" | "wxs" => "XML",
        _ => return None,
    })
}

fn count_loc(root: &Path) -> anyhow::Result<Loc> {
    let out = git_raw(root, &["-c", "core.quotepath=off", "ls-files", "--cached", "--others", "--exclude-standard", "-z"])?;
    let mut by: HashMap<&'static str, (u64, u64)> = HashMap::new();
    let mut total = 0;
    let mut files = 0;
    for rel in String::from_utf8_lossy(&out).split('\0').filter(|s| !s.is_empty()) {
        let Some(lang) = language(rel) else { continue };
        let p = root.join(rel);
        let Ok(md) = std::fs::metadata(&p) else { continue };
        if !md.is_file() || md.len() > 4 * 1024 * 1024 {
            continue;
        }
        let Ok(bytes) = std::fs::read(&p) else { continue };
        if !is_text(&bytes) {
            continue;
        }
        let n = bytes.split(|&b| b == b'\n').filter(|l| l.iter().any(|c| !c.is_ascii_whitespace())).count() as u64;
        let e = by.entry(lang).or_default();
        e.0 += n;
        e.1 += 1;
        total += n;
        files += 1;
    }
    let mut languages: Vec<(String, u64, u64)> = by.into_iter().map(|(k, (l, f))| (k.to_string(), l, f)).collect();
    languages.sort_by_key(|l| std::cmp::Reverse(l.1));
    Ok(Loc { root: root.display().to_string(), total, files, languages })
}

/// Lines of code of the project `dir` is in (cached for a minute per repository).
pub fn loc(dir: &str) -> anyhow::Result<Loc> {
    static CACHE: OnceLock<Mutex<HashMap<String, (Instant, Loc)>>> = OnceLock::new();
    let top = PathBuf::from(git(Path::new(dir), &["rev-parse", "--show-toplevel"])?.replace('/', "\\"));
    let key = top.display().to_string().to_ascii_lowercase();
    let cache = CACHE.get_or_init(Default::default);
    if let Some((at, l)) = cache.lock().get(&key) {
        if at.elapsed() < Duration::from_secs(60) {
            return Ok(l.clone());
        }
    }
    let l = count_loc(&top)?;
    cache.lock().insert(key, (Instant::now(), l.clone()));
    Ok(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "diff --git a/src/a.rs b/src/a.rs\nindex 1111111..2222222 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,3 +1,4 @@ fn main() {\n line1\n-old\n+new\n+added\n line3\n@@ -10,2 +11,2 @@\n x\n-y\n+z\ndiff --git a/my file.txt b/my file.txt\nnew file mode 100644\nindex 0000000..3333333\n--- /dev/null\n+++ b/my file.txt\n@@ -0,0 +1 @@\n+hello\n\\ No newline at end of file\ndiff --git a/old.txt b/new.txt\nsimilarity index 100%\nrename from old.txt\nrename to new.txt\ndiff --git a/img.png b/img.png\nBinary files a/img.png and b/img.png differ\n";

    #[test]
    fn parses_files_and_hunks() {
        let f = parse(SAMPLE);
        assert_eq!(f.len(), 4);
        assert_eq!((f[0].path.as_str(), f[0].hunks.len(), f[0].additions, f[0].deletions), ("src/a.rs", 2, 3, 2));
        assert_eq!((f[0].hunks[1].old_start, f[0].hunks[1].new_start), (10, 11));
        assert_eq!(f[0].hunks[0].lines, vec![" line1", "-old", "+new", "+added", " line3"]);
        assert_eq!((f[1].path.as_str(), f[1].status.as_str()), ("my file.txt", "added"));
        assert_eq!(f[1].hunks[0].lines.last().unwrap(), "\\ No newline at end of file");
        assert_eq!((f[2].path.as_str(), f[2].old_path.as_deref(), f[2].status.as_str()), ("new.txt", Some("old.txt"), "renamed"));
        assert!(f[3].binary);
        // a hunk patch is the file header plus that hunk
        let p = hunk_patch(&f[0], &f[0].hunks[1]);
        assert!(p.starts_with("diff --git a/src/a.rs b/src/a.rs\nindex"));
        assert!(p.ends_with("@@ -10,2 +11,2 @@\n x\n-y\n+z\n"));
    }

    #[test]
    fn unquotes_paths() {
        assert_eq!(unquote("\"a\\tb\""), "a\tb");
        assert_eq!(unquote("\"caf\\303\\251.txt\""), "café.txt");
        assert_eq!(strip_ab("b/x y.txt"), "x y.txt");
    }

    #[test]
    fn stage_revert_in_a_scratch_repo() {
        let base = std::env::temp_dir().join(format!("hivetty-review-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let g = |args: &[&str]| git(&base, args).unwrap();
        g(&["init", "-q", "-b", "main"]);
        let body: String = (1..=30).map(|i| format!("line {i}\n")).collect();
        std::fs::write(base.join("a.txt"), &body).unwrap();
        g(&["add", "."]);
        g(&["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-q", "-m", "init"]);
        // two separate edits -> two hunks
        std::fs::write(base.join("a.txt"), body.replace("line 2\n", "line 2 changed\n").replace("line 28\n", "line 28 changed\n")).unwrap();
        std::fs::write(base.join("new.rs"), "fn x() {}\n").unwrap();
        let root = base.display().to_string();
        let d = diff(&root).unwrap();
        assert_eq!(d.unstaged[0].hunks.len(), 2);
        assert_eq!(d.untracked[0].path, "new.rs");
        // stage the first hunk only
        act(&root, &d.sig, "unstaged", "a.txt", Some(0), "stage").unwrap();
        let d = diff(&root).unwrap();
        assert_eq!((d.staged[0].hunks.len(), d.unstaged[0].hunks.len()), (1, 1));
        assert!(d.staged[0].hunks[0].lines.iter().any(|l| l == "+line 2 changed"));
        // a stale signature is refused
        assert!(act(&root, "stale", "unstaged", "a.txt", Some(0), "revert").is_err());
        // revert the remaining unstaged hunk; unstage the staged one
        act(&root, &d.sig, "unstaged", "a.txt", Some(0), "revert").unwrap();
        let d = diff(&root).unwrap();
        assert!(d.unstaged.is_empty());
        act(&root, &d.sig, "staged", "a.txt", Some(0), "unstage").unwrap();
        let d = diff(&root).unwrap();
        assert!(d.staged.is_empty() && d.unstaged.len() == 1);
        act(&root, &d.sig, "untracked", "new.rs", None, "stage").unwrap();
        let d = diff(&root).unwrap();
        assert_eq!(d.staged[0].status, "added");
        let l = count_loc(&base).unwrap();
        // .txt is not source; new.rs is
        assert_eq!((l.total, l.files), (1, 1));
        assert_eq!(l.languages.iter().find(|x| x.0 == "Rust").map(|x| x.1), Some(1));
        std::fs::remove_dir_all(&base).ok();
    }
}
