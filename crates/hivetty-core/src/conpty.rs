//! The ConPTY Hivetty ships (`conpty\conpty.dll` + `conpty\OpenConsole.exe` next to the
//! executable, from Microsoft's Microsoft.Windows.Console.ConPTY package).
//!
//! portable-pty calls `LoadLibrary("conpty.dll")` the first time it creates a pseudoconsole and
//! falls back to the one built into Windows (kernel32). Loading our copy by full path first
//! makes that call find it, and conpty.dll starts the OpenConsole.exe beside it. Nothing else's
//! DLL search order changes.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static IN_USE: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Env var: set to `inbox` to use Windows' own ConPTY.
pub const ENV: &str = "HIVETTY_CONPTY";

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut std::ffi::c_void;
}

/// The folder with the shipped ConPTY next to `exe_dir`, if both files are there.
pub fn bundled_dir(exe_dir: &Path) -> Option<PathBuf> {
    let d = exe_dir.join("conpty");
    (d.join("conpty.dll").is_file() && d.join("OpenConsole.exe").is_file()).then_some(d)
}

/// Use the shipped ConPTY from `dir` for every pseudoconsole this process creates. Call before
/// the first one. Returns whether it's in use (the first call decides).
pub fn use_bundled(dir: Option<&Path>) -> bool {
    IN_USE
        .get_or_init(|| {
            if std::env::var(ENV).is_ok_and(|v| v.eq_ignore_ascii_case("inbox")) {
                return None;
            }
            let dll = dir?.join("conpty.dll");
            let wide: Vec<u16> = dll.as_os_str().encode_wide_nul();
            let h = unsafe { LoadLibraryW(wide.as_ptr()) };
            (!h.is_null()).then(|| dll.parent().unwrap_or(Path::new("")).to_path_buf())
        })
        .is_some()
}

/// The ConPTY in use: Some(folder) for the shipped one, None for Windows' own.
pub fn in_use() -> Option<PathBuf> {
    IN_USE.get().cloned().flatten()
}

trait EncodeWideNul {
    fn encode_wide_nul(&self) -> Vec<u16>;
}

impl EncodeWideNul for std::ffi::OsStr {
    fn encode_wide_nul(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().chain(std::iter::once(0)).collect()
    }
}
