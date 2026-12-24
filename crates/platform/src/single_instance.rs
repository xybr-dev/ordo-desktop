//! One running Ordo per installation.
//!
//! A claim is an operating-system lock on a file beside the preferences. The
//! system drops it when the process ends for any reason, so a crash never
//! blocks the next start. The holder's process id is kept in a second file,
//! because a Windows lock also blocks reads of the locked file.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::Path;

const LOCK_FILE: &str = "instance.lock";
const PID_FILE: &str = "instance.pid";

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

        assert!(matches!(claim(&scratch.0), Claim::Held(_)));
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
