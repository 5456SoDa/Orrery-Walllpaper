//! System tray icon and menu.
//!
//! The tray icon requires a Win32 message loop on the thread that created it,
//! so [`spawn_tray`] owns a dedicated thread and forwards menu choices to the
//! application as [`TrayAction`] values.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::thread::{self, JoinHandle};

use anyhow::{Context, anyhow, bail};
use tray_icon::menu::{Menu, MenuEvent, MenuEventHandler, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PostThreadMessageW, TranslateMessage, WM_QUIT,
};

/// The placeholder icon, embedded so the binary stays self-contained.
const TRAY_ICON: &[u8] = include_bytes!("../../assets/tray.ico");

/// Menu entries in display order: id, label, action.
const MENU_ENTRIES: [(&str, &str, TrayAction); 5] = [
    ("pause", "Pause", TrayAction::Pause),
    ("resume", "Resume", TrayAction::Resume),
    ("next", "Next wallpaper", TrayAction::Next),
    ("settings", "Settings", TrayAction::OpenSettings),
    ("quit", "Quit", TrayAction::Quit),
];

/// An action the user picked from the tray menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    Pause,
    Resume,
    Next,
    OpenSettings,
    Quit,
}

/// A running tray icon. Dropping it removes the icon and stops its thread.
pub struct TrayHandle {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl Drop for TrayHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Create the tray icon and menu on a dedicated thread.
///
/// Every menu choice is sent to `sender` as a [`TrayAction`].
pub fn spawn_tray(sender: Sender<TrayAction>) -> anyhow::Result<TrayHandle> {
    let (ready_sender, ready_receiver) = channel();
    let thread = thread::Builder::new()
        .name("orrery-tray".to_owned())
        .spawn(move || run_tray(sender, ready_sender))
        .context("spawning the tray thread")?;

    match ready_receiver.recv() {
        Ok(Ok(thread_id)) => Ok(TrayHandle {
            thread_id,
            thread: Some(thread),
        }),
        Ok(Err(error)) => {
            let _ = thread.join();
            Err(error)
        }
        Err(_) => {
            let _ = thread.join();
            Err(anyhow!("the tray thread exited before it was ready"))
        }
    }
}

/// Body of the tray thread: build the icon, report the thread id, then run the
/// message loop until [`TrayHandle`] asks it to quit.
fn run_tray(sender: Sender<TrayAction>, ready: Sender<anyhow::Result<u32>>) {
    let thread_id = unsafe { GetCurrentThreadId() };
    let (tray, previous_handler) = match build_tray(&sender) {
        Ok(tray) => tray,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    if ready.send(Ok(thread_id)).is_err() {
        drop(tray);
        MenuEvent::set_event_handler(previous_handler);
        return;
    }

    message_loop();
    drop(tray);
    MenuEvent::set_event_handler(previous_handler);
}

/// Create the menu, icon and tray icon, and route menu events to `sender`.
fn build_tray(sender: &Sender<TrayAction>) -> anyhow::Result<(TrayIcon, Option<MenuEventHandler>)> {
    let menu = Menu::new();
    let mut actions = HashMap::new();
    for (index, (id, label, action)) in MENU_ENTRIES.iter().enumerate() {
        if index + 1 == MENU_ENTRIES.len() {
            menu.append(&PredefinedMenuItem::separator())
                .context("adding the menu separator")?;
        }
        let item = MenuItem::with_id(*id, label, true, None);
        actions.insert(item.id().clone(), *action);
        menu.append(&item)
            .with_context(|| format!("adding the menu item {label}"))?;
    }

    let (rgba, width, height) = decode_ico(TRAY_ICON).context("decoding the tray icon")?;
    let icon = Icon::from_rgba(rgba, width, height).context("building the tray icon image")?;
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Orrery")
        .with_icon(icon)
        .build()
        .context("creating the tray icon")?;

    let sender = sender.clone();
    let previous_handler = MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        if let Some(action) = actions.get(&event.id) {
            let _ = sender.send(*action);
        }
    })));
    Ok((tray, previous_handler))
}

/// Pump Win32 messages until a `WM_QUIT` arrives.
fn message_loop() {
    let mut message = MSG::default();
    loop {
        let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
        if result.0 == 0 || result.0 == -1 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

/// Decode the largest 32-bit image from an ICO file into top-down RGBA pixels.
fn decode_ico(bytes: &[u8]) -> anyhow::Result<(Vec<u8>, u32, u32)> {
    if bytes.len() < 6 {
        bail!("icon file is truncated");
    }
    let count = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));

    let mut best: Option<(u32, usize, usize)> = None;
    for index in 0..count {
        let entry = 6 + index * 16;
        if entry + 16 > bytes.len() {
            bail!("icon directory is truncated");
        }
        let width = if bytes[entry] == 0 {
            256
        } else {
            u32::from(bytes[entry])
        };
        let depth = u16::from_le_bytes([bytes[entry + 6], bytes[entry + 7]]);
        let size = u32::from_le_bytes(bytes[entry + 8..entry + 12].try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(bytes[entry + 12..entry + 16].try_into().unwrap()) as usize;
        if depth != 32 {
            continue;
        }
        if offset.checked_add(size).is_none_or(|end| end > bytes.len()) {
            bail!("icon image is outside the file");
        }
        if best.is_none_or(|(best_width, ..)| width > best_width) {
            best = Some((width, offset, size));
        }
    }
    let Some((_, offset, size)) = best else {
        bail!("icon contains no 32-bit image");
    };

    let data = &bytes[offset..offset + size];
    if data.len() < 40 {
        bail!("icon bitmap header is truncated");
    }
    let header_size = u32::from_le_bytes(data[0..4].try_into().unwrap()) as usize;
    let width = i32::from_le_bytes(data[4..8].try_into().unwrap());
    let height = i32::from_le_bytes(data[8..12].try_into().unwrap());
    let depth = u16::from_le_bytes(data[14..16].try_into().unwrap());
    let compression = u32::from_le_bytes(data[16..20].try_into().unwrap());
    if width <= 0 || height <= 0 || depth != 32 || compression != 0 {
        bail!("icon image is not an uncompressed 32-bit bitmap");
    }
    let (width, height) = (width as u32, height as u32 / 2);
    let pixel_bytes = width as usize * height as usize * 4;
    if header_size + pixel_bytes > data.len() {
        bail!("icon pixel data is truncated");
    }

    // ICO bitmaps are bottom-up BGRA; convert to top-down RGBA.
    let mut rgba = vec![0u8; pixel_bytes];
    for row in 0..height as usize {
        let source = header_size + row * width as usize * 4;
        let target = (height as usize - 1 - row) * width as usize * 4;
        for column in 0..width as usize {
            let s = source + column * 4;
            let t = target + column * 4;
            rgba[t] = data[s + 2];
            rgba[t + 1] = data[s + 1];
            rgba[t + 2] = data[s];
            rgba[t + 3] = data[s + 3];
        }
    }
    Ok((rgba, width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_icon_decodes_to_32_bit_rgba() {
        let (rgba, width, height) = decode_ico(TRAY_ICON).expect("the embedded icon must decode");
        assert_eq!((width, height), (32, 32));
        assert_eq!(rgba.len(), 32 * 32 * 4);
        assert!(
            rgba.iter().skip(3).step_by(4).any(|&alpha| alpha > 0),
            "the icon must have visible pixels"
        );
    }
}
