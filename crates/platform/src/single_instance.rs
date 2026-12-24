//! One running Ordo per installation.
//!
//! A claim is an operating-system lock on a file beside the preferences. The
//! system drops it when the process ends for any reason, so a crash never
//! blocks the next start. The holder's process id is kept in a second file,
//! because a Windows lock also blocks reads of the locked file.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::Path;
use std::time::Duration;

const LOCK_FILE: &str = "instance.lock";
const PID_FILE: &str = "instance.pid";
/// Long enough for another Ordo to finish opening its window, or to close.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(5);
/// A raised window may belong to an Ordo that is quitting or has crashed, so
/// the lock is tried for this much longer before leaving.
const LINGER_AFTER_RAISE: Duration = Duration::from_secs(2);
/// Short enough that a handover is not noticed.
const RETRY: Duration = Duration::from_millis(100);

/// The held lock. Dropping it lets another Ordo start.
#[derive(Debug)]
pub struct InstanceGuard {
    _lock: File,
}

/// What [`claim`] found.
#[derive(Debug)]
pub enum Claim {
    /// This process is the only Ordo. Keep the guard until it exits.
    Held(InstanceGuard),
    /// Another Ordo holds the lock. `pid` is `None` when its id cannot be read.
    Running { pid: Option<u32> },
    /// The lock could not be tried, so nothing is known.
    Unknown(io::Error),
}

/// Tries to become the only Ordo using `directory`, creating it if needed.
pub fn claim(directory: &Path) -> Claim {
    let lock = fs::create_dir_all(directory).and_then(|()| {
        File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join(LOCK_FILE))
    });
    let lock = match lock {
        Ok(lock) => lock,
        Err(error) => return Claim::Unknown(error),
    };
    match lock.try_lock() {
        Ok(()) => {
            // Best effort: without it a second start cannot find this window,
            // but is still refused.
            let _ = fs::write(directory.join(PID_FILE), std::process::id().to_string());
            Claim::Held(InstanceGuard { _lock: lock })
        }
        Err(TryLockError::WouldBlock) => Claim::Running {
            pid: fs::read_to_string(directory.join(PID_FILE))
                .ok()
                .and_then(|text| text.trim().parse().ok()),
        },
        Err(TryLockError::Error(error)) => Claim::Unknown(error),
    }
}

/// What a start does next.
#[derive(Debug)]
pub enum Start {
    /// Open normally and keep the guard until the process ends.
    Open(InstanceGuard),
    /// Open anyway: refusing to start on a Mass day is worse.
    OpenUnclaimed(io::Error),
    /// Another Ordo is running and its window was raised.
    Leave,
    /// Another process holds the lock and shows no operator window. Nothing may
    /// write to the store; say so and end.
    StillClosing,
}

/// What [`decide_start`] needs from the machine.
pub trait Startup {
    /// A clock that only moves forward, from any fixed origin.
    fn now(&mut self) -> Duration;
    fn wait(&mut self, time: Duration);
    fn claim(&mut self) -> Claim;
    /// Raises the operator window of `pid`, returning whether it found one.
    fn raise(&mut self, pid: u32) -> bool;
}

/// Claims the installation, or hands over to the Ordo that already has it. The
/// running window is raised at most once.
pub fn decide_start(startup: &mut impl Startup) -> Start {
    let search_until = startup.now() + SEARCH_TIMEOUT;
    let mut leave_at = None;
    loop {
        let pid = match startup.claim() {
            Claim::Held(guard) => return Start::Open(guard),
            Claim::Unknown(error) => return Start::OpenUnclaimed(error),
            Claim::Running { pid } => pid,
        };
        match leave_at {
            Some(at) if startup.now() >= at => return Start::Leave,
            Some(_) => {}
            None if pid.is_some_and(|pid| startup.raise(pid)) => {
                leave_at = Some(startup.now() + LINGER_AFTER_RAISE);
            }
            None if startup.now() >= search_until => return Start::StillClosing,
            None => {}
        }
        startup.wait(RETRY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    const CHILD_DIRECTORY: &str = "ORDO_TEST_CLAIM_DIRECTORY";
    const CHILD_TEST: &str = "single_instance::tests::child_process_that_holds_a_claim";
    const READY_FILE: &str = "ready";

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            Self(std::env::temp_dir().join(format!(
                "ordo-instance-{name}-{}-{unique}",
                std::process::id()
            )))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    struct OwnChild(Child);

    impl Drop for OwnChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Does nothing in a normal run. The test below starts it in a second
    /// process, where it claims the directory and waits to be killed.
    #[test]
    fn child_process_that_holds_a_claim() {
        let Some(directory) = std::env::var_os(CHILD_DIRECTORY) else {
            return;
        };
        let directory = PathBuf::from(directory);
        let claim = claim(&directory);
        assert!(matches!(claim, Claim::Held(_)));
        fs::write(directory.join(READY_FILE), "").unwrap();
        // Bounded, so a parent that dies never leaves this process behind.
        std::thread::sleep(Duration::from_secs(60));
    }

    #[test]
    fn a_second_process_is_refused_until_the_first_one_is_killed() {
        let scratch = Scratch::new("processes");
        let mut child = OwnChild(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", CHILD_TEST])
                .env(CHILD_DIRECTORY, &scratch.0)
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let deadline = Instant::now() + Duration::from_secs(30);
        while !scratch.0.join(READY_FILE).exists() {
            assert!(Instant::now() < deadline, "the child never claimed");
            std::thread::sleep(Duration::from_millis(10));
        }

        match claim(&scratch.0) {
            Claim::Running { pid } => assert_eq!(pid, Some(child.0.id())),
            other => panic!("expected a refusal, got {other:?}"),
        }

        child.0.kill().unwrap();
        child.0.wait().unwrap();

        // Windows may release the lock of a killed process a little late.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match claim(&scratch.0) {
                Claim::Held(_) => break,
                other => assert!(Instant::now() < deadline, "still refused: {other:?}"),
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// A machine whose clock moves only when the decision waits.
    struct Machine {
        now: Duration,
        /// When the lock can be claimed; never if absent.
        free_at: Option<Duration>,
        /// When the running Ordo has a window to raise; never if absent.
        window_at: Option<Duration>,
        raised: u32,
        scratch: Scratch,
    }

    impl Machine {
        fn new(free_at: Option<u64>, window_at: Option<u64>) -> Self {
            Self {
                now: Duration::ZERO,
                free_at: free_at.map(Duration::from_millis),
                window_at: window_at.map(Duration::from_millis),
                raised: 0,
                scratch: Scratch::new("decision"),
            }
        }
    }

    impl Startup for Machine {
        fn now(&mut self) -> Duration {
            self.now
        }

        fn wait(&mut self, time: Duration) {
            self.now += time;
            assert!(self.now < Duration::from_secs(60), "never decided");
        }

        fn claim(&mut self) -> Claim {
            if self.free_at.is_some_and(|at| self.now >= at) {
                claim(&self.scratch.0)
            } else {
                Claim::Running { pid: Some(1) }
            }
        }

        fn raise(&mut self, _pid: u32) -> bool {
            let found = self.window_at.is_some_and(|at| self.now >= at);
            self.raised += u32::from(found);
            found
        }
    }

    #[test]
    fn a_running_ordo_is_raised_once_and_left_after_the_linger() {
        let mut machine = Machine::new(None, Some(0));

        assert!(matches!(decide_start(&mut machine), Start::Leave));
        assert_eq!(machine.raised, 1);
        assert_eq!(machine.now, LINGER_AFTER_RAISE);
    }

    #[test]
    fn an_ordo_that_quits_after_being_raised_is_replaced() {
        let mut machine = Machine::new(Some(1_500), Some(0));

        assert!(matches!(decide_start(&mut machine), Start::Open(_)));
        assert_eq!(machine.raised, 1);
    }

    #[test]
    fn a_crashed_ordo_whose_window_lingers_is_replaced() {
        let mut machine = Machine::new(Some(100), Some(0));

        assert!(matches!(decide_start(&mut machine), Start::Open(_)));
    }

    #[test]
    fn a_lock_released_late_with_no_window_is_still_claimed() {
        let mut machine = Machine::new(Some(4_900), None);

        assert!(matches!(decide_start(&mut machine), Start::Open(_)));
        assert_eq!(machine.raised, 0);
    }

    #[test]
    fn a_window_that_appears_late_is_raised_and_then_left() {
        let mut machine = Machine::new(None, Some(4_900));

        assert!(matches!(decide_start(&mut machine), Start::Leave));
        assert_eq!(machine.raised, 1);
    }

    #[test]
    fn a_held_lock_with_no_window_is_reported_as_still_closing() {
        let mut machine = Machine::new(None, None);

        assert!(matches!(decide_start(&mut machine), Start::StillClosing));
        assert_eq!(machine.now, SEARCH_TIMEOUT);
    }

    #[test]
    fn a_claim_that_cannot_be_made_still_opens() {
        struct Broken;
        impl Startup for Broken {
            fn now(&mut self) -> Duration {
                Duration::ZERO
            }
            fn wait(&mut self, _time: Duration) {}
            fn claim(&mut self) -> Claim {
                Claim::Unknown(io::ErrorKind::PermissionDenied.into())
            }
            fn raise(&mut self, _pid: u32) -> bool {
                false
            }
        }

        assert!(matches!(decide_start(&mut Broken), Start::OpenUnclaimed(_)));
    }

    #[test]
    fn a_damaged_or_missing_process_id_file_still_refuses_a_second_claim() {
        let scratch = Scratch::new("damaged");
        let _first = claim(&scratch.0);

        fs::write(scratch.0.join(PID_FILE), "not a number").unwrap();
        assert!(matches!(claim(&scratch.0), Claim::Running { pid: None }));

        fs::remove_file(scratch.0.join(PID_FILE)).unwrap();
        assert!(matches!(claim(&scratch.0), Claim::Running { pid: None }));
    }

    #[test]
    fn a_directory_that_cannot_be_made_is_reported_as_unknown() {
        let scratch = Scratch::new("unknown");
        fs::write(&scratch.0, "a file, not a directory").unwrap();

        assert!(matches!(claim(&scratch.0), Claim::Unknown(_)));
        fs::remove_file(&scratch.0).unwrap();
    }
}
