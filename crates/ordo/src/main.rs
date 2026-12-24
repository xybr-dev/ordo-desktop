use std::time::{Duration, Instant};

use gpui::App;
use gpui_platform::application;
use ordo::open_native_runtime;
use ordo::performance::StartupClock;
use platform::preferences::installation_preferences_path;
use platform::single_instance::{Claim, InstanceGuard, claim};
use platform::window_activation::bring_to_front;
use platform::windows::OPERATOR_WINDOW_TITLES;

/// Long enough for another Ordo to finish opening or closing its window.
const HANDOVER_TIMEOUT: Duration = Duration::from_secs(5);
/// Short enough that the handover is not noticed.
const HANDOVER_RETRY: Duration = Duration::from_millis(100);

/// What a start does next. The guard is absent when the claim could not be made.
enum Start {
    Open(Option<InstanceGuard>),
    Leave,
}

fn main() {
    // Must be the first statement: startup time is measured from here.
    StartupClock::capture_process_start();
    // The claim is held until the process ends.
    let Start::Open(_instance) = only_instance() else {
        return;
    };
    application().run(|cx: &mut App| {
        open_native_runtime(cx).expect("the native runtime should open");
        cx.activate(true);
    });
}

/// Claims the installation, or raises the Ordo that already has it. A claim
/// that cannot be made still opens: refusing to start on a Mass day is worse.
fn only_instance() -> Start {
    let directory = match installation_preferences_path() {
        Ok(path) => path.parent().map(ToOwned::to_owned).unwrap_or(path),
        Err(error) => {
            eprintln!("could not check for another Ordo: {error}");
            return Start::Open(None);
        }
    };
    let deadline = Instant::now() + HANDOVER_TIMEOUT;
    loop {
        match claim(&directory) {
            Claim::Held(guard) => return Start::Open(Some(guard)),
            Claim::Unknown(error) => {
                eprintln!("could not check for another Ordo: {error}");
                return Start::Open(None);
            }
            Claim::Running { pid } => {
                let raised = pid.is_some_and(|pid| bring_to_front(pid, &OPERATOR_WINDOW_TITLES));
                if raised || Instant::now() >= deadline {
                    return Start::Leave;
                }
                std::thread::sleep(HANDOVER_RETRY);
            }
        }
    }
}
