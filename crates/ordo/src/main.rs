use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::App;
use gpui_platform::application;
use ordo::open_native_runtime;
use ordo::performance::StartupClock;
use ordo::still_closing::open_still_closing_window;
use platform::preferences::installation_preferences_path;
use platform::single_instance::{Claim, Start, Startup, claim, decide_start};
use platform::window_activation::bring_to_front;
use platform::windows::OPERATOR_WINDOW_TITLES;

fn main() {
    // Must be the first statement: startup time is measured from here.
    StartupClock::capture_process_start();
    // The claim is held until the process ends.
    let _instance = match only_instance() {
        Start::Open(guard) => Some(guard),
        Start::OpenUnclaimed(error) => {
            eprintln!("could not check for another Ordo: {error}");
            None
        }
        Start::Leave => return,
        Start::StillClosing => {
            application().run(|cx: &mut App| {
                open_still_closing_window(cx).expect("the still-closing window should open");
                cx.activate(true);
            });
            return;
        }
    };
    application().run(|cx: &mut App| {
        open_native_runtime(cx).expect("the native runtime should open");
        cx.activate(true);
    });
}

/// Claims the installation, or hands over to the Ordo that already has it.
fn only_instance() -> Start {
    let directory = match installation_preferences_path() {
        Ok(path) => path.parent().map(ToOwned::to_owned).unwrap_or(path),
        Err(error) => return Start::OpenUnclaimed(error),
    };
    decide_start(&mut Machine {
        directory,
        started: Instant::now(),
    })
}

struct Machine {
    directory: PathBuf,
    started: Instant,
}

impl Startup for Machine {
    fn now(&mut self) -> Duration {
        self.started.elapsed()
    }

    fn wait(&mut self, time: Duration) {
        std::thread::sleep(time);
    }

    fn claim(&mut self) -> Claim {
        claim(&self.directory)
    }

    fn raise(&mut self, pid: u32) -> bool {
        bring_to_front(pid, &OPERATOR_WINDOW_TITLES)
    }
}
