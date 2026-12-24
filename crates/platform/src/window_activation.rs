//! Bringing the running Ordo's operator window to the front (Decision 318).
//!
//! This is the workspace's third audited `unsafe` module, beside
//! `process_memory` and `display::monitor_identity`. `cargo xtask verify`
//! allows exactly these three. Everything outside the Windows inner module is
//! safe and pure.

/// The window class GPUI creates its windows with. A console window belonging
/// to the same process has another, whatever its title says.
const GPUI_WINDOW_CLASS: &str = "Zed::Window";

/// Whether a window is an operator window: a GPUI window with an operator
/// title. A window without a title, such as the congregation output window,
/// never is.
fn is_operator_window(class: &str, title: &str, operator_titles: &[&str]) -> bool {
    class == GPUI_WINDOW_CLASS && !title.is_empty() && operator_titles.contains(&title)
}

/// Restores and raises the first visible operator window of process `pid`,
/// without waiting on that process. Returns whether such a window was found,
/// even if the system refused it the foreground. Always `false` off Windows.
pub fn bring_to_front(pid: u32, operator_titles: &[&str]) -> bool {
    imp::bring_to_front(pid, operator_titles)
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, SW_RESTORE, SetForegroundWindow, ShowWindowAsync,
    };
    use windows_sys::core::BOOL;

    /// Longer than any operator title or the GPUI class name, so truncated text
    /// never matches one.
    const TEXT_CAPACITY: usize = 64;

    struct Search<'a> {
        pid: u32,
        titles: &'a [&'a str],
        found: Option<HWND>,
    }

    pub(super) fn bring_to_front(pid: u32, titles: &[&str]) -> bool {
        let mut search = Search {
            pid,
            titles,
            found: None,
        };
        // SAFETY: `visit` matches `WNDENUMPROC`, and the parameter is a live,
        // exclusive `Search`. The call is synchronous, so the pointer is not
        // used after it returns.
        unsafe { EnumWindows(Some(visit), &raw mut search as LPARAM) };
        let Some(window) = search.found else {
            return false;
        };
        // SAFETY: a handle is only a value; a window closed since the search
        // makes these calls fail without touching memory.
        let raised = unsafe {
            if IsIconic(window) != 0 {
                // Posted, so a hung first Ordo cannot hang this one.
                ShowWindowAsync(window, SW_RESTORE);
            }
            SetForegroundWindow(window)
        };
        if raised == 0 {
            eprintln!("found the running Ordo, but Windows refused to bring it to the front");
        }
        true
    }

    /// The first `length` units of `buffer`; empty if the length is not one the
    /// call could have written.
    fn text(buffer: &[u16], length: i32) -> String {
        usize::try_from(length)
            .ok()
            .and_then(|length| buffer.get(..length))
            .map(String::from_utf16_lossy)
            .unwrap_or_default()
    }

    /// Stops the enumeration (returns 0) at the first matching window.
    unsafe extern "system" fn visit(window: HWND, parameter: LPARAM) -> BOOL {
        // SAFETY: `parameter` is the `Search` that `bring_to_front` passed to
        // `EnumWindows`, which calls this only while that borrow is live.
        let search = unsafe { &mut *(parameter as *mut Search<'_>) };
        let mut owner = 0u32;
        // SAFETY: the out-pointer is a live `u32` that the call writes once.
        unsafe { GetWindowThreadProcessId(window, &mut owner) };
        // SAFETY: takes the handle by value.
        if owner != search.pid || unsafe { IsWindowVisible(window) } == 0 {
            return 1;
        }
        let mut class = [0u16; TEXT_CAPACITY];
        // SAFETY: the buffer is live and the capacity passed is its length; the
        // call writes at most that many units.
        let length = unsafe { GetClassNameW(window, class.as_mut_ptr(), TEXT_CAPACITY as i32) };
        let class = text(&class, length);
        let mut title = [0u16; TEXT_CAPACITY];
        // SAFETY: as above.
        let length = unsafe { GetWindowTextW(window, title.as_mut_ptr(), TEXT_CAPACITY as i32) };
        let title = text(&title, length);
        if super::is_operator_window(&class, &title, search.titles) {
            search.found = Some(window);
            return 0;
        }
        1
    }
}

#[cfg(not(windows))]
mod imp {
    pub(super) fn bring_to_front(_pid: u32, _titles: &[&str]) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::congregation_window::congregation_window_options;
    use crate::display::{DisplayId, OutputPlacement, PlacementBounds};
    use crate::windows::{OPERATOR_WINDOW_TITLES, preparation_window_options};

    fn title_of(options: gpui::WindowOptions) -> String {
        options
            .titlebar
            .and_then(|titlebar| titlebar.title)
            .map(|title| title.to_string())
            .unwrap_or_default()
    }

    #[test]
    fn the_operator_window_title_is_accepted() {
        let options = preparation_window_options(gpui::Bounds::default());

        assert!(is_operator_window(
            GPUI_WINDOW_CLASS,
            &title_of(options),
            &OPERATOR_WINDOW_TITLES
        ));
    }

    #[test]
    fn a_console_window_with_the_operator_title_is_refused() {
        assert!(!is_operator_window(
            "ConsoleWindowClass",
            "Ordo",
            &OPERATOR_WINDOW_TITLES
        ));
    }

    #[test]
    fn the_vendored_gpui_still_creates_windows_with_the_expected_class() {
        let source = include_str!("../../../vendor/gpui-pre-windows/src/window.rs");

        assert!(source.contains(&format!(
            "const WINDOW_CLASS_NAME: PCWSTR = w!(\"{GPUI_WINDOW_CLASS}\");"
        )));
    }

    #[test]
    fn the_congregation_output_window_title_is_refused() {
        let options = congregation_window_options(&OutputPlacement {
            display: DisplayId::new(1),
            bounds: PlacementBounds::new(0.0, 0.0, 1920.0, 1080.0),
        });
        let title = title_of(options);

        assert!(!is_operator_window(
            GPUI_WINDOW_CLASS,
            &title,
            &OPERATOR_WINDOW_TITLES
        ));
        assert!(!is_operator_window(GPUI_WINDOW_CLASS, &title, &[""]));
    }

    #[test]
    fn a_title_that_only_resembles_an_operator_title_is_refused() {
        for title in [
            "ordo",
            "Ordo ",
            "Ordo - Notepad",
            "Ordo walking-skeleton lab",
        ] {
            assert!(
                !is_operator_window(GPUI_WINDOW_CLASS, title, &OPERATOR_WINDOW_TITLES),
                "{title:?}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_process_with_no_operator_window_is_not_found() {
        assert!(!bring_to_front(std::process::id(), &OPERATOR_WINDOW_TITLES));
    }
}
