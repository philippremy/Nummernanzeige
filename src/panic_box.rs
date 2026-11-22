//! Shows panics in a Windows message box.
//!
//! The app is a console program, so on Windows a panic would only flash its
//! message in a console window that closes right away. This hook shows the
//! message in a message box as well, so the user can read it (and take a
//! screenshot of it). The default hook still runs first, so the message also
//! goes to stderr.

/// Installs the hook. Does nothing outside Windows.
pub fn install() {
    #[cfg(windows)]
    {
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            default_hook(info);
            windows::show(&message(info));
        }));
    }
}

/// The panic message plus where in the source it happened.
#[cfg(windows)]
fn message(info: &std::panic::PanicHookInfo<'_>) -> String {
    let payload = info.payload();
    let text = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("Unbekannter Fehler");
    let location = info
        .location()
        .map(|l| format!("\n\nOrt: {}:{}:{}", l.file(), l.line(), l.column()))
        .unwrap_or_default();
    format!("Die Nummernanzeige ist auf einen Fehler gestoßen und wird beendet.\n\n{text}{location}")
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;

    const MB_OK: u32 = 0x0000_0000;
    const MB_ICONERROR: u32 = 0x0000_0010;
    const MB_TASKMODAL: u32 = 0x0000_2000;
    const MB_SETFOREGROUND: u32 = 0x0001_0000;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
    }

    /// UTF-16 with a terminating zero, as the W functions expect. Interior
    /// zeros would cut the text short, so they are replaced.
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16()
            .map(|c| if c == 0 { u16::from(b' ') } else { c })
            .chain(std::iter::once(0))
            .collect()
    }

    /// Shows a modal error box and returns once it is closed.
    pub fn show(text: &str) {
        let text = wide(text);
        let caption = wide("Nummernanzeige – Fehler");
        // SAFETY: both pointers point to zero-terminated UTF-16 buffers that
        // live until the call returns; a null owner window is allowed.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                caption.as_ptr(),
                MB_OK | MB_ICONERROR | MB_TASKMODAL | MB_SETFOREGROUND,
            );
        }
    }
}
