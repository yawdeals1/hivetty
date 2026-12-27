//! Windows-level attention: toast notifications, taskbar flash, and a taskbar overlay badge.

use hivetty_core::model::Notification;
use tauri::image::Image;
use tauri::{AppHandle, Manager, UserAttentionType};
use tauri_plugin_notification::NotificationExt;

/// `prompt`: the permission prompt this is about, when the toast shows all of it; offers Allow / Deny.
pub fn toast(app: &AppHandle, n: &Notification, ws_name: &str, app_focused: bool, prompt: Option<String>) {
    let Some(win) = app.get_window("main") else { return };
    if app_focused {
        // The in-app ring/badge is enough when the user is looking at Hivetty.
        return;
    }
    let title = match &n.title {
        Some(t) => format!("{t} · {ws_name}"),
        None => ws_name.to_string(),
    };
    let body = n.body.clone();
    let pane = n.pane;
    let app = app.clone();
    // Window APIs round-trip through the main thread; never make PTY reader threads wait on that.
    std::thread::spawn(move || {
        let approve = prompt.is_some();
        let mut b = app.notification().builder().id(crate::agents::toast_id(pane, prompt)).title(title).body(body);
        if approve {
            b = b.action_type_id(crate::agents::TOAST_APPROVE);
        }
        let _ = b.show();
        let _ = win.request_user_attention(Some(UserAttentionType::Informational));
    });
}

/// Blue dot overlay on the taskbar button while anything is unread.
pub fn set_badge(app: &AppHandle, on: bool) {
    let Some(win) = app.get_window("main") else { return };
    std::thread::spawn(move || {
        let _ = win.set_overlay_icon(on.then(badge_image));
    });
}

fn badge_image() -> Image<'static> {
    const N: u32 = 32;
    let mut rgba = vec![0u8; (N * N * 4) as usize];
    let c = (N as f32 - 1.0) / 2.0;
    for y in 0..N {
        for x in 0..N {
            let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
            let i = ((y * N + x) * 4) as usize;
            // white ring around a blue disc, anti-aliased edge
            let outer = (c + 0.5 - d).clamp(0.0, 1.0);
            if outer <= 0.0 {
                continue;
            }
            let inner = (c - 2.5 - d).clamp(0.0, 1.0);
            let (r, g, b) = (
                255.0 * (1.0 - inner) + 0x4a as f32 * inner,
                255.0 * (1.0 - inner) + 0xa8 as f32 * inner,
                255.0 * (1.0 - inner) + 0xff as f32 * inner,
            );
            rgba[i] = r as u8;
            rgba[i + 1] = g as u8;
            rgba[i + 2] = b as u8;
            rgba[i + 3] = (outer * 255.0) as u8;
        }
    }
    Image::new_owned(rgba, N, N)
}

/// Hivetty's attention chime: a short two-note bell (A5 then E6) with slightly inharmonic
/// overtones, so it doesn't sound like any of the stock Windows sounds. Synthesized once into an
/// in-memory WAV and played without blocking. Bursts (several agents finishing at once) play once.
pub fn attention_sound() {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = crate::app::now_ms();
    let last = LAST.load(Ordering::Relaxed);
    if now.saturating_sub(last) < 1500 || LAST.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_err() {
        return;
    }
    play_chime();
}

#[cfg(windows)]
fn play_chime() {
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    static WAV: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let wav = WAV.get_or_init(chime_wav);
    // SAFETY: the WAV lives for the whole process, as SND_ASYNC|SND_MEMORY requires.
    unsafe {
        PlaySoundW(wav.as_ptr().cast(), std::ptr::null_mut(), SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

#[cfg(not(windows))]
fn play_chime() {}

fn chime_wav() -> Vec<u8> {
    const RATE: u32 = 44100;
    // (start s, fundamental Hz, decay s, level)
    const NOTES: [(f32, f32, f32, f32); 2] = [(0.0, 880.0, 0.18, 0.8), (0.11, 1318.5, 0.32, 1.0)];
    // Bell-like partials: ratio to the fundamental, relative level.
    const PARTIALS: [(f32, f32); 3] = [(1.0, 1.0), (2.76, 0.28), (5.40, 0.10)];
    let len = (RATE as f32 * 0.85) as usize;
    let mut samples = vec![0f32; len];
    for &(start, f0, decay, level) in &NOTES {
        let s0 = (start * RATE as f32) as usize;
        for (i, out) in samples.iter_mut().enumerate().skip(s0) {
            let t = (i - s0) as f32 / RATE as f32;
            let attack = (t / 0.004).min(1.0);
            let mut v = 0.0;
            for &(ratio, amp) in &PARTIALS {
                // higher partials die away faster, like a struck bell
                v += amp * (std::f32::consts::TAU * f0 * ratio * t).sin() * (-t * ratio.sqrt() / decay).exp();
            }
            *out += level * attack * v;
        }
    }
    let peak = samples.iter().fold(0f32, |m, s| m.max(s.abs())).max(1e-6);
    let gain = 0.32 / peak;
    let data: Vec<u8> = samples.iter().flat_map(|s| (((s * gain).clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes()).collect();
    let mut wav = Vec::with_capacity(44 + data.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&(RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
    wav.extend_from_slice(&data);
    wav
}

#[cfg(test)]
mod tests {
    #[test]
    fn chime_is_a_valid_wav() {
        let w = super::chime_wav();
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()) as usize, w.len() - 8);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize, w.len() - 44);
    }
}
