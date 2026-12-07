//! Pasting non-text clipboard content into terminals: copied files paste their paths, and images
//! (screenshots, "Copy image") are saved as PNGs whose path is pasted. Coding agents such as
//! Claude Code and Codex turn a pasted image path into an attachment.

use crate::config::data_dir;
use anyhow::{anyhow, Result};
use hivetty_core::layout::PaneId;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::AppHandle;

/// Saved clipboard images older than this are deleted on the next image paste.
const KEEP_FOR: Duration = Duration::from_secs(7 * 24 * 3600);

pub fn clipboard_dir() -> PathBuf {
    data_dir().join("clipboard")
}

/// Files or an image on the clipboard, as the text to paste into `pane`. `Ok(None)` when the
/// clipboard holds neither, or when an ssh pane uploads first and pastes by itself.
pub fn paste_non_text(app: &AppHandle, pane: PaneId) -> Result<Option<String>> {
    let mut cb = arboard::Clipboard::new().map_err(|e| anyhow!("clipboard unavailable: {e}"))?;
    let files: Vec<String> = cb.get().file_list().unwrap_or_default().into_iter().map(|p| p.display().to_string()).collect();
    if !files.is_empty() {
        return crate::remote::paths_for_pane(app, pane, files);
    }
    let Ok(img) = cb.get_image() else { return Ok(None) };
    let path = save_png(img.width, img.height, img.bytes.into_owned())?;
    crate::remote::paths_for_pane(app, pane, vec![path.display().to_string()])
}

fn save_png(w: usize, h: usize, rgba: Vec<u8>) -> Result<PathBuf> {
    let dir = clipboard_dir();
    std::fs::create_dir_all(&dir)?;
    prune(&dir);
    let buf = image::RgbaImage::from_raw(w as u32, h as u32, rgba).ok_or_else(|| anyhow!("clipboard image has an unexpected size"))?;
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let path = dir.join(format!("clipboard-{ms}.png"));
    buf.save_with_format(&path, image::ImageFormat::Png)?;
    Ok(path)
}

fn prune(dir: &std::path::Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let now = SystemTime::now();
    for ent in rd.flatten() {
        let old = ent.metadata().and_then(|m| m.modified()).map(|t| now.duration_since(t).unwrap_or_default() > KEEP_FOR).unwrap_or(false);
        if old {
            let _ = std::fs::remove_file(ent.path());
        }
    }
}
