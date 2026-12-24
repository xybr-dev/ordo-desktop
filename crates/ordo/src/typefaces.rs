//! The installed faces every live composition takes (Decision 317).
//!
//! The app loads the installed Arial Black once, in one task it owns: the file
//! is read and checked off the GPUI thread, registered with GPUI, and compared
//! glyph for glyph with the canonical shaper. Composition waits for that
//! answer, so no frame is drawn with the stand-in only because it was early.
//! A face that fails any step is left out of both paint paths for the whole
//! run, and the reason goes to stderr.
//!
//! [`stop`] ends the task at shutdown and releases everyone waiting.

use std::{
    borrow::Cow,
    convert::Infallible,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

use async_channel::{Receiver, Sender};
use domain::themes::ordo_black;
use gpui::{App, AppContext as _, Global, Task, WindowTextSystem};
use rendering::{
    InstalledFaces, NoBackgrounds, ResolvedTheme, fonts::CanonicalFont, resolve_theme,
};

use crate::performance::display_path::verify_installed_face;

type Outcome = Result<InstalledFaces, String>;

/// A handle on the faces, settled or still loading. Cloning shares them.
#[derive(Clone)]
pub struct SlideFaces {
    outcome: Arc<OnceLock<Outcome>>,
    /// Closed once the outcome is set, or nobody will set it.
    settled: Receiver<Infallible>,
}

/// The one right to say what was loaded.
pub struct Publisher {
    outcome: Arc<OnceLock<Outcome>>,
    _open: Sender<Infallible>,
}

impl Publisher {
    pub fn publish(self, outcome: Result<InstalledFaces, String>) {
        let _ = self.outcome.set(outcome);
    }
}

impl SlideFaces {
    /// Faces nobody has answered for yet.
    pub fn pending() -> (Publisher, Self) {
        let (open, settled) = async_channel::bounded(1);
        let outcome = Arc::new(OnceLock::new());
        let publisher = Publisher {
            outcome: outcome.clone(),
            _open: open,
        };
        (publisher, Self { outcome, settled })
    }

    pub fn is_settled(&self) -> bool {
        self.settled.is_closed()
    }

    /// The faces as they stand: none until they have settled.
    pub fn installed(&self) -> InstalledFaces {
        match self.outcome.get() {
            Some(Ok(faces)) => faces.clone(),
            _ => InstalledFaces::default(),
        }
    }

    /// Why the installed face is not used.
    pub fn rejection(&self) -> Option<String> {
        self.outcome.get()?.as_ref().err().cloned()
    }

    /// Ordo Black with these faces, once they have settled.
    pub async fn theme(&self) -> ResolvedTheme {
        // Nothing is ever sent: the channel closing is the signal.
        let _ = self.settled.recv().await;
        self.resolve()
    }

    /// [`Self::theme`] for a worker thread. Never call it on the GPUI thread.
    pub fn theme_blocking(&self) -> ResolvedTheme {
        let _ = self.settled.recv_blocking();
        self.resolve()
    }

    /// Releases everyone waiting; they get the faces as they stand.
    pub fn abandon(&self) {
        self.settled.close();
    }

    fn resolve(&self) -> ResolvedTheme {
        resolve_theme(&ordo_black(), &NoBackgrounds, &self.installed()).theme
    }
}

/// No installed face, settled.
impl Default for SlideFaces {
    fn default() -> Self {
        let (publisher, faces) = Self::pending();
        publisher.publish(Ok(InstalledFaces::default()));
        faces
    }
}

/// The app's one owner of the faces and of the task that loads them.
struct Owner {
    faces: SlideFaces,
    /// Dropped, and so cancelled, by [`stop`] or with the app.
    loading: Option<Task<()>>,
}

impl Global for Owner {}

/// The app's faces; none, settled, when nothing was loaded.
pub fn slide_faces(cx: &App) -> SlideFaces {
    cx.try_global::<Owner>()
        .map(|owner| owner.faces.clone())
        .unwrap_or_default()
}

/// Ends the loading task and releases everyone waiting for it.
pub fn stop(cx: &mut App) {
    if cx.has_global::<Owner>() {
        let owner = cx.global_mut::<Owner>();
        owner.faces.abandon();
        owner.loading = None;
    }
}

/// Starts loading the Arial Black at `arial_black` and makes the result the
/// app's faces. Call it once, after [`ui::init`]. `None` loads nothing.
pub fn load(arial_black: Option<PathBuf>, cx: &mut App) -> SlideFaces {
    let Some(path) = arial_black else {
        let faces = SlideFaces::default();
        cx.set_global(Owner {
            faces: faces.clone(),
            loading: None,
        });
        return faces;
    };
    let (publisher, faces) = SlideFaces::pending();
    let read = cx.background_spawn(async move { read(&path) });
    let loading = cx.spawn(async move |cx| {
        let read = read.await;
        cx.update(|cx| {
            let outcome = read.and_then(|faces| register(faces, cx));
            if let Err(reason) = &outcome {
                eprintln!("Arial Black is not used; slides draw with the stand-in: {reason}");
            }
            publisher.publish(outcome);
        });
    });
    cx.set_global(Owner {
        faces: faces.clone(),
        loading: Some(loading),
    });
    faces
}

fn read(path: &Path) -> Outcome {
    // File access off the GPUI thread; the note counts only if it moves back.
    crate::performance::hot_path::note(crate::performance::hot_path::HotPathKind::FileAccess);
    let bytes = platform::installed_fonts::read_font_file(path)
        .map_err(|error| format!("{} could not be read: {error}", path.display()))?;
    InstalledFaces::with_arial_black(bytes.into()).map_err(|error| error.to_string())
}

/// Gives GPUI the bytes the canonical path draws, and checks it draws them.
fn register(faces: InstalledFaces, cx: &mut App) -> Outcome {
    let Some(bytes) = faces.bytes(CanonicalFont::ArialBlack) else {
        return Ok(faces);
    };
    cx.text_system()
        .add_fonts(vec![Cow::Owned(bytes.to_vec())])
        .map_err(|error| format!("GPUI could not register it: {error}"))?;
    let shaper = WindowTextSystem::new(cx.text_system().clone());
    verify_installed_face(&shaper, cx, CanonicalFont::ArialBlack, bytes)
        .map_err(|mismatch| mismatch.to_string())?;
    Ok(faces)
}

#[cfg(test)]
mod tests {
    use std::{
        path::{Path, PathBuf},
        sync::atomic::{AtomicUsize, Ordering},
    };

    use gpui::TestAppContext;

    use super::*;

    /// A file in a directory of its own, removed with it.
    struct TemporaryFont(PathBuf);

    impl TemporaryFont {
        fn holding(bytes: &[u8]) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let directory = std::env::temp_dir().join(format!(
                "ordo-typefaces-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&directory).unwrap();
            std::fs::write(directory.join("face.ttf"), bytes).unwrap();
            Self(directory)
        }

        fn path(&self) -> PathBuf {
            self.0.join("face.ttf")
        }
    }

    impl Drop for TemporaryFont {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn started(cx: &mut TestAppContext, path: &Path) -> SlideFaces {
        cx.update(ui::init).unwrap();
        let faces = cx.update(|cx| load(Some(path.to_owned()), cx));
        cx.run_until_parked();
        faces
    }

    fn assert_stands_in(faces: &SlideFaces, reason: &str) {
        assert!(faces.is_settled());
        assert!(!faces.installed().has_arial_black());
        let said = faces.rejection().unwrap_or_default();
        assert!(said.contains(reason), "{said:?} does not say {reason:?}");
    }

    #[gpui::test]
    fn a_missing_arial_black_leaves_the_stand_in_and_says_why(cx: &mut TestAppContext) {
        let font = TemporaryFont::holding(b"");
        let faces = started(cx, &font.0.join("absent.ttf"));
        assert_stands_in(&faces, "could not be read");
    }

    #[gpui::test]
    fn a_damaged_arial_black_leaves_the_stand_in_and_says_why(cx: &mut TestAppContext) {
        let font = TemporaryFont::holding(b"not a font");
        let faces = started(cx, &font.path());
        assert_stands_in(&faces, "cannot be read as a font");
    }

    #[gpui::test]
    fn a_file_of_another_family_leaves_the_stand_in_and_says_why(cx: &mut TestAppContext) {
        let font = TemporaryFont::holding(rendering::fonts::ATKINSON_HYPERLEGIBLE_NEXT);
        let faces = started(cx, &font.path());
        assert_stands_in(&faces, "not the expected family");
    }

    #[gpui::test]
    fn a_face_gpui_resolves_differently_is_dropped_for_the_whole_run(cx: &mut TestAppContext) {
        // The test text system answers with synthetic glyph ids, which is what
        // resolving to another face looks like.
        let font = TemporaryFont::holding(&rendering::fonts::renamed_primary("Arial Black"));
        let faces = started(cx, &font.path());
        assert_stands_in(&faces, "did not resolve");
    }

    #[gpui::test]
    fn the_app_starts_and_composes_with_a_damaged_arial_black(cx: &mut TestAppContext) {
        // The runtime's workers are real threads.
        cx.executor().allow_parking();
        let font = TemporaryFont::holding(b"not a font");
        let runtime = cx
            .update(|cx| {
                crate::open_native_runtime_with_face(
                    cx,
                    font.0.join("preferences.json"),
                    font.path(),
                )
            })
            .unwrap();
        cx.run_until_parked();
        let (reply, composed) = std::sync::mpsc::channel();
        runtime
            .canonical_commands()
            .send(crate::canonical::CanonicalCommand::Compose {
                environment: ui::environment::UiEnvironment::new(
                    Default::default(),
                    ui::environment::ResolvedAppearance::Light,
                ),
                window_scale: 1.0,
                content: rendering::TemplateContent {
                    kind: rendering::TemplateKind::Lyrics,
                    header: None,
                    body: "Gloria".to_owned(),
                    footer: None,
                    image: None,
                },
                reply,
            })
            .unwrap();
        let composed = composed.recv_timeout(std::time::Duration::from_secs(30));
        assert!(composed.is_ok_and(|frame| frame.is_ok()));
        runtime
            .operator()
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
        assert_eq!(runtime.shutdown_report(), Some(Vec::new()));
    }

    #[gpui::test]
    fn the_app_hands_every_caller_the_faces_it_loaded(cx: &mut TestAppContext) {
        let font = TemporaryFont::holding(b"not a font");
        started(cx, &font.path());
        let faces = cx.update(|cx| slide_faces(cx));
        assert!(faces.rejection().is_some());
    }

    #[gpui::test]
    fn an_app_that_loads_no_face_has_settled_on_none(cx: &mut TestAppContext) {
        let faces = cx.update(|cx| slide_faces(cx));
        assert!(faces.is_settled());
        assert!(!faces.installed().has_arial_black());
    }

    #[gpui::test]
    fn composition_waits_until_the_faces_have_settled(cx: &mut TestAppContext) {
        let (publisher, faces) = SlideFaces::pending();
        let waiting = faces.clone();
        let composed = cx.background_executor.spawn(async move {
            waiting.theme().await;
        });
        cx.run_until_parked();
        assert!(!composed.is_ready());
        publisher.publish(Ok(InstalledFaces::default()));
        cx.run_until_parked();
        assert!(composed.is_ready());
    }

    #[test]
    fn abandoned_faces_release_whoever_is_waiting() {
        let (_publisher, faces) = SlideFaces::pending();
        let waiting = faces.clone();
        let waiter = std::thread::spawn(move || {
            waiting.theme_blocking();
        });
        faces.abandon();
        waiter.join().unwrap();
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn the_installed_arial_black_resolves_to_the_canonical_glyph_ids() {
        // The real DirectWrite text system, as in the bundled faces' check, and
        // the only test that reads the installed file: which family DirectWrite
        // files a face under depends on that file. A PC without it has nothing
        // to check.
        let Some(installed) =
            platform::installed_fonts::arial_black_path().and_then(|path| std::fs::read(path).ok())
        else {
            return;
        };
        let text_system = gpui_platform::current_platform(false).text_system();
        let mut cx =
            TestAppContext::build_with_text_system(gpui::TestDispatcher::new(0), None, text_system);
        let font = TemporaryFont::holding(&installed);
        let faces = started(&mut cx, &font.path());
        assert_eq!(faces.rejection(), None);
        assert!(faces.installed().has_arial_black());
    }
}
