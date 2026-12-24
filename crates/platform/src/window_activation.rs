//! Bringing the running Ordo's operator window to the front (Decision 318).
//!
//! This is the workspace's third audited `unsafe` module, beside
//! `process_memory` and `display::monitor_identity`. `cargo xtask verify`
//! allows exactly these three. Everything outside the Windows inner module is
//! safe and pure.

/// Whether a window title names an operator window. A window without a title,
/// such as the congregation output window, never does.
fn is_operator_title(title: &str, operator_titles: &[&str]) -> bool {
    !title.is_empty() && operator_titles.contains(&title)
}

/// Restores and raises the first visible window of process `pid` whose title is
/// one of `operator_titles`. Returns whether such a window was found. Always
/// `false` off Windows.
pub fn bring_to_front(pid: u32, operator_titles: &[&str]) -> bool {
    imp::bring_to_front(pid, operator_titles)
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    use windows_sys::core::BOOL;

    /// Longer than any operator title, so a truncated title never matches one.
    const TITLE_CAPACITY: usize = 64;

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
        unsafe {
            if IsIconic(window) != 0 {
                ShowWindow(window, SW_RESTORE);
            }
            SetForegroundWindow(window);
        }
        true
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
        let mut title = [0u16; TITLE_CAPACITY];
        // SAFETY: the buffer is live and the capacity passed is its length; the
        // call writes at most that many units.
        let length = unsafe { GetWindowTextW(window, title.as_mut_ptr(), TITLE_CAPACITY as i32) };
        let title = usize::try_from(length)
            .ok()
            .and_then(|length| title.get(..length))
            .map(String::from_utf16_lossy);
        if title.is_some_and(|title| super::is_operator_title(&title, search.titles)) {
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

        assert!(is_operator_title(
            &title_of(options),
            &OPERATOR_WINDOW_TITLES
        ));
    }

    #[test]
    fn the_congregation_output_window_title_is_refused() {
        let options = congregation_window_options(&OutputPlacement {
            display: DisplayId::new(1),
            bounds: PlacementBounds::new(0.0, 0.0, 1920.0, 1080.0),
        });
        let title = title_of(options);

        assert!(!is_operator_title(&title, &OPERATOR_WINDOW_TITLES));
        assert!(!is_operator_title(&title, &[""]));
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
                !is_operator_title(title, &OPERATOR_WINDOW_TITLES),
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
