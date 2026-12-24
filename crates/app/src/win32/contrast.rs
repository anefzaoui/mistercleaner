//! Windows' contrast themes ("high contrast", #39): whether one is on, and its colours. Every
//! function here is in user32, as on Windows 7 SP1.

use std::sync::atomic::{AtomicBool, Ordering};

use egui::Color32;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{
    COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, COLOR_WINDOW,
    COLOR_WINDOWTEXT, GetSysColor, InvalidateRect, SYS_COLOR_INDEX,
};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SPI_GETHIGHCONTRAST, SystemParametersInfoW, WM_SETTINGCHANGE, WM_SYSCOLORCHANGE,
    WM_THEMECHANGED,
};

use crate::theme::contrast::Colours;

/// Windows said that its settings, colours or theme changed since [`take_changed`] was last asked.
static CHANGED: AtomicBool = AtomicBool::new(false);

/// The contrast theme's colours while one is on.
pub fn colours() -> Option<Colours> {
    is_on().then(|| Colours {
        window: colour(COLOR_WINDOW),
        text: colour(COLOR_WINDOWTEXT),
        highlight: colour(COLOR_HIGHLIGHT),
        highlight_text: colour(COLOR_HIGHLIGHTTEXT),
        off: colour(COLOR_GRAYTEXT),
        link: colour(COLOR_HOTLIGHT),
    })
}

fn is_on() -> bool {
    let mut hc = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: a plain query into a structure of the size it names.
    let ok =
        unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, (&raw mut hc).cast(), 0) };
    ok != 0 && hc.dwFlags & HCF_HIGHCONTRASTON != 0
}

fn colour(index: SYS_COLOR_INDEX) -> Color32 {
    // SAFETY: takes an index, answers a value.
    from_colorref(unsafe { GetSysColor(index) })
}

/// A COLORREF: red in its lowest byte, then green, then blue.
fn from_colorref(c: u32) -> Color32 {
    let [r, g, b, _] = c.to_le_bytes();
    Color32::from_rgb(r, g, b)
}

/// The main window's procedure hands every message here: one that may change what
/// [`colours`] or Windows' app mode answers is noted, and the window drawn again.
pub(super) fn hear(w: HWND, msg: u32) {
    if matches!(msg, WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED) {
        CHANGED.store(true, Ordering::Relaxed);
        // SAFETY: the handle is the live window's, inside its own procedure; no rectangle means
        // the whole window.
        unsafe { InvalidateRect(w, std::ptr::null(), 0) };
    }
}

/// Whether [`hear`] noted a change since this was last asked.
pub fn take_changed() -> bool {
    CHANGED.swap(false, Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_colours_are_read_red_first() {
        assert_eq!(
            from_colorref(0x00FF_8040),
            Color32::from_rgb(0x40, 0x80, 0xFF)
        );
    }

    /// Only the messages that may change the colours are noted, each once. No window gets them:
    /// a null handle, for which InvalidateRect would redraw every window, is never passed on.
    #[test]
    fn other_messages_are_not_noted() {
        use windows_sys::Win32::UI::WindowsAndMessaging::WM_CLOSE;
        take_changed();
        hear(std::ptr::null_mut(), WM_CLOSE);
        assert!(!take_changed());
    }
}
