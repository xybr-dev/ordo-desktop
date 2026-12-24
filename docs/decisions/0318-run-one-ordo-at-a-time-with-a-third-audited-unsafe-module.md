---
id: 318
title: Run one Ordo at a time, with a third audited unsafe module
status: accepted
date: 2026-12-24
recorded: 2026-12-24
tags: [platform]
supersedes: []
superseded_by: null
amends: [269, 312]
amended_by: []
sources: [crates/platform/src/single_instance.rs, crates/platform/src/window_activation.rs]
---

# Run one Ordo at a time, with a third audited unsafe module

## Context

Nothing stopped a second Ordo from starting. Two processes would share one parish store, one
preferences file and one recovery journal, and could fight over the congregation display. The owner
decided that only one Ordo runs, and that opening it again brings the running one to the front.

Raising another process's window on Windows needs `unsafe` calls, and Decisions
[269](0269-allow-one-audited-unsafe-module-for-process-memory-record.md) and
[312](0312-allow-a-second-audited-unsafe-module-for-monitor-identity.md) allow no further opted-out
module without a new decision.

## Decision

- **The claim.** The product entry point holds a `std::fs::File::try_lock` on `ordo/instance.lock`,
  beside the preferences, for the life of the process. Its process id goes in `ordo/instance.pid`,
  because a Windows lock also blocks reads of the locked file. The system drops the lock when the
  process ends for any reason, so a crash never blocks a start. This part is safe code.
- **A second start** raises the running operator window once, then keeps trying the lock for 2 s,
  because that window may belong to an Ordo that is quitting or has crashed. If the lock frees, it
  starts normally; otherwise it exits with code 0. While no window is found (the first is starting or
  closing), it retries the lock and the window every 100 ms for up to 5 s.
- **A lock still held with no operator window** after those 5 s opens a small window that says "Ordo
  is still closing." and "Wait a moment and open it again. If this keeps happening, end Ordo in Task
  Manager or restart the PC.", with a Close button. It opens no store, worker or preferences, so there
  is never a second writer. Its title is not an operator title, so it is never the one raised.
- **A claim that cannot be tried** still starts Ordo and writes the reason to stderr. Refusing to
  start on a Mass day is worse than a second copy.
- Labs, tests and `open_native_runtime_at` never claim.
- `crates/platform/src/window_activation.rs` is the third module allowed to opt out of the workspace
  `unsafe_code` lint. `cargo xtask verify` allows exactly the three files.
- Its `unsafe` is limited to `EnumWindows`, `GetWindowThreadProcessId`, `IsWindowVisible`,
  `GetClassNameW`, `GetWindowTextW`, `IsIconic`, `ShowWindowAsync(SW_RESTORE)` and
  `SetForegroundWindow`. No pointer outlives its call. Off Windows the module compiles to a safe
  stub. A refused foreground request is written to stderr.
- It touches only a visible window of the claiming process that has GPUI's window class
  (`Zed::Window`) and an operator window title. `ordo.exe` is a console program, so its console window
  can carry the title "Ordo" too; a test fails if the vendored class name changes. The operator window
  is now titled "Ordo". The congregation output window has no title, so it is never picked.
- `windows-sys =0.61.2` gains only the `Win32_UI_WindowsAndMessaging` feature. No new crate is added.

## Alternatives considered

- **A named mutex.** It needs more `unsafe`, while the standard library's file lock is safe and is
  released just as surely.
- **Refuse the second start without raising the window.** The operator would see nothing happen.
- **A message to the running process over a pipe or socket.** It adds a listener with an owner and a
  shutdown, and Windows would still not let the background process take the foreground.

## Consequences

- On other platforms a second start raises nothing, so after 5 s it shows the still-closing message.
- **Known limit: a redirected network `APPDATA`.** File locks on a network share may be unreliable or
  shared between computers, so two copies could run, or one computer could block another.
- **Known limit: one user in two Windows sessions.** Both share the lock, but a window in the other
  session cannot be found, so the second start shows the still-closing message.
- A new operator window title must be added to `OPERATOR_WINDOW_TITLES`, and the congregation window
  must stay untitled.
- Any further `unsafe` module needs another decision.
