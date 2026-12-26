//! The words a Song item holds itself, its copy of an Arrangement or lyrics
//! written for this Mass, edited in the order they are sung. Occurrences of one
//! section share its words, which are edited once.

use domain::{
    identity::{ArrangementId, MassItemId, MassPlanId, OccurrenceId, RevisionId, SectionId},
    mass_planning::{ChosenSong, ItemContent, MassPlanError, MassPlans, ShownArrangement},
    revisions::RevisionEntity,
    song_library::{ArrangementLyrics, SongLibraryError, Step, match_key},
};
use gpui::{AnyElement, App, Context, Div, ParentElement, SharedString, Window, div, prelude::*};
use storage::{MassPlanContent, RevisionContent, StorageError};
use ui::{
    overlay::Toast,
    primitives::{Availability, button::Button},
    tokens,
};

use super::{Planner, Slot, song::section_keys};
use crate::{
    edit_session::SaveState,
    library::rows::Row,
    masses::{
        editing::{RETRY_BEFORE_CHOICE, StructureEditor as _},
        shared::ask,
    },
    songs::store::fresh_entity,
    three_panes::{Look, PaneOwner as _},
};

/// Narrower than this beside its Slides, a text goes above them.
const WORDS_WIDTH: f32 = 240.0;

const LIBRARY_CHANGED: &str = "Not copied: the Library\u{2019}s arrangement changed after it was \
                               shown. Check it and try again.";
const UNREAD: &str = "Not copied: the Library\u{2019}s arrangement couldn\u{2019}t be read.";
const ITEM_CHANGED: &str = "Not copied: this item or its Mass changed in the meantime. Check it and \
                            try again.";
const UNSAVED: &str = "Not copied: the last change couldn\u{2019}t be saved. Retry the save first.";

/// What the pane calls each section of `lyrics`, in their order. The label is
/// what the congregation sees, so a later section with the same one is told
/// apart here and not in the label.
pub(super) fn section_names(lyrics: &ArrangementLyrics) -> Vec<String> {
    let mut before: Vec<String> = Vec::new();
    let names = lyrics.sections.iter().map(|section| {
        let label = section.label.as_deref().unwrap_or("Unlabeled section");
        let key = match_key(label);
        let alike = before.iter().filter(|held| **held == key).count();
        before.push(key);
        match alike {
            0 => label.to_owned(),
            _ => format!("{label} ({})", alike + 1),
        }
    });
    names.collect()
}

/// Gives `occurrence` the section `own`, after every other one with its label,
/// so that none of them is called something else.
fn fork(
    lyrics: &mut ArrangementLyrics,
    occurrence: OccurrenceId,
    own: SectionId,
) -> Result<(), SongLibraryError> {
    if !lyrics.fork_occurrence(occurrence, own)? {
        return Ok(());
    }
    let key = |label: &Option<String>| label.as_deref().map(match_key);
    let alike = |lyrics: &ArrangementLyrics| {
        let at = lyrics.sections.iter().position(|held| held.id == own)?;
        let next = lyrics.sections.get(at + 1)?;
        Some(key(&next.label) == key(&lyrics.sections.get(at)?.label))
    };
    while alike(lyrics) == Some(true) {
        lyrics.move_section(own, Step::Down)?;
    }
    Ok(())
}

/// The operation that stores the lyrics an item holds itself. `own` says they
/// are for this Mass only rather than a copy.
fn put_lyrics(
    id: MassItemId,
    own: bool,
    lyrics: ArrangementLyrics,
) -> impl FnOnce(&mut MassPlans, MassPlanId, RevisionId) -> Result<(), MassPlanError> {
    move |plans: &mut MassPlans, plan, next| {
        if own {
            plans.set_own_lyrics(plan, next, id, lyrics)
        } else {
            plans.edit_song_copy(plan, next, id, lyrics)
        }
    }
}

impl Planner {
    /// The lyrics the item holds itself, and whether they are for this Mass
    /// only.
    pub(super) fn held_lyrics(
        &self,
        id: MassItemId,
        cx: &App,
    ) -> Option<(ArrangementLyrics, bool)> {
        let content = self.draft().session.read(cx).content();
        let ItemContent::Song(content) = content.sections.item(id)?.content() else {
            return None;
        };
        let song = content.song.as_ref()?;
        Some((song.lyrics()?.clone(), matches!(song, ChosenSong::Own(_))))
    }

    /// The working copy after `apply` to the lyrics the item holds itself, when
    /// that changes anything.
    fn with_lyrics<T>(
        &mut self,
        id: MassItemId,
        apply: impl FnOnce(&mut ArrangementLyrics) -> Result<T, SongLibraryError>,
        cx: &mut Context<Self>,
    ) -> Option<MassPlanContent> {
        let (mut lyrics, own) = self.held_lyrics(id, cx)?;
        apply(&mut lyrics).ok()?;
        self.after(put_lyrics(id, own, lyrics), cx)
    }

    /// One action on them, saved at once. Says whether it was.
    fn change_lyrics<T>(
        &mut self,
        id: MassItemId,
        apply: impl FnOnce(&mut ArrangementLyrics) -> Result<T, SongLibraryError>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(next) = self.with_lyrics(id, apply, cx) else {
            return false;
        };
        self.commit(next, RETRY_BEFORE_CHOICE, cx)
    }

    /// Stores the words typed for `section`, wherever it is sung.
    pub(super) fn words_typed(
        &mut self,
        id: MassItemId,
        section: SectionId,
        typed: &str,
        cx: &mut Context<Self>,
    ) {
        let Some((mut lyrics, own)) = self.held_lyrics(id, cx) else {
            return;
        };
        let written = lyrics.set_section_lyrics(section, typed.to_owned());
        if written.is_ok() {
            self.type_in(put_lyrics(id, own, lyrics), cx);
        }
    }

    /// **Customize for this Mass**: copies the Arrangement `of` as `shown`,
    /// once storage says which revision that is.
    pub(in crate::masses) fn customize_song(
        &mut self,
        id: MassItemId,
        of: ArrangementId,
        shown: ArrangementLyrics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editors.song.copying.contains_key(&id) {
            return;
        }
        // Its button goes with it.
        window.focus(&self.panes().middle_focus().clone(), cx);
        let slot = self.library().read(cx).storage_slot();
        let latest = ask(&slot, move |storage| {
            storage.latest_revision(RevisionEntity::Arrangement(of))
        });
        let copying = cx.spawn(async move |planner, cx| {
            let read = match latest.await {
                Ok(revision) => {
                    let content = ask(&slot, move |storage| storage.revision_content(revision));
                    content.await.map(|content| (revision, content))
                }
                Err(error) => Err(error),
            };
            let _ = planner.update(cx, |planner, cx| {
                planner.editors.song.copying.remove(&id);
                if let Some(why) = planner.copy_song(id, (of, shown), read, cx) {
                    let toast = Toast::failure(why);
                    planner.overlays().clone().notify(toast, cx);
                }
                cx.notify();
            });
        });
        self.editors.song.copying.insert(id, copying);
    }

    /// Whether the item is still there without a copy, and if so the
    /// Arrangement it shows.
    fn uncopied(&self, id: MassItemId, cx: &App) -> Option<Option<ArrangementId>> {
        let content = self.draft().session.read(cx).content();
        let ItemContent::Song(content) = content.sections.item(id)?.content() else {
            return None;
        };
        match &content.song {
            Some(ChosenSong::Library { copy: Some(_), .. }) => None,
            song => Some(song.as_ref().and_then(ChosenSong::arrangement)),
        }
    }

    /// Makes the copy, unless the Library no longer has what was shown. Says
    /// why not, when nothing else has said it.
    fn copy_song(
        &mut self,
        id: MassItemId,
        (arrangement, shown): (ArrangementId, ArrangementLyrics),
        read: Result<(RevisionId, RevisionContent), StorageError>,
        cx: &mut Context<Self>,
    ) -> Option<&'static str> {
        if self.uncopied(id, cx)? != Some(arrangement) {
            return Some(ITEM_CHANGED);
        }
        let revision = match read {
            Ok((revision, RevisionContent::Arrangement(content))) if content.lyrics() == shown => {
                revision
            }
            Ok(_) => return Some(LIBRARY_CHANGED),
            Err(error) => {
                eprintln!("an Arrangement could not be read to copy it: {error}");
                return Some(UNREAD);
            }
        };
        if self.save_state(cx) == SaveState::CouldntSave {
            return Some(UNSAVED);
        }
        let shown = ShownArrangement {
            arrangement,
            revision,
            lyrics: shown,
        };
        let copy =
            move |plans: &mut MassPlans, plan, next| plans.customize_song(plan, next, id, shown);
        let Some(next) = self.after(copy, cx) else {
            return Some(ITEM_CHANGED);
        };
        // A refusal has a toast of its own.
        self.commit(next, RETRY_BEFORE_CHOICE, cx);
        None
    }

    /// The words of `lyrics`, which the item holds itself, in the order they
    /// are sung, and what can be sung again.
    pub(super) fn song_words(
        &mut self,
        id: MassItemId,
        lyrics: &ArrangementLyrics,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let names = section_names(lyrics);
        let mut part = look.column();
        for at in 0..lyrics.sequence.len() {
            part = part.children(self.song_row(id, (lyrics, &names), at, look, window, cx));
        }
        if lyrics.sequence.is_empty() {
            let said = match lyrics.sections.is_empty() {
                true => "There are no sections to sing.",
                false => "No section is sung. Add one below.",
            };
            part = part.child(
                look.meta(said)
                    .debug_selector(|| "song-nothing-sung".into()),
            );
        }
        if lyrics.sections.is_empty() {
            return part;
        }
        let mut adds = div()
            .flex()
            .flex_wrap()
            .gap(look.size(tokens::spacing::RELATED));
        for (section, name) in lyrics.sections.iter().zip(&names) {
            let section = section.id;
            let planner = cx.weak_entity();
            let key = SharedString::from(format!("song-add-{}", section.entity()));
            let button = Button::new(key, format!("Add {name}"), look.environment)
                .on_surface(look.surface())
                .on_activate(move |_, cx| {
                    let _ = planner.update(cx, |planner, cx| planner.sing_again(id, section, cx));
                });
            adds = adds.child(button);
        }
        let adds = self.part("song-adds", look, adds, cx);
        part.child(
            look.stack()
                .child(look.label("Sing a section at the end"))
                .child(adds),
        )
    }

    /// One occurrence: its words where its section is first sung, and
    /// otherwise where they are.
    fn song_row(
        &mut self,
        id: MassItemId,
        (lyrics, names): (&ArrangementLyrics, &[String]),
        at: usize,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (placed, of) = lyrics
            .sequence
            .get(at)
            .map(|held| (held.id, held.section))?;
        let sections = &lyrics.sections;
        let index = sections.iter().position(|section| section.id == of)?;
        let (section, name) = (sections.get(index)?, names.get(index)?);
        let first = lyrics.sequence.iter().position(|held| held.section == of)?;
        let times = lyrics.occurrences_of(of);
        let number = at + 1;
        let named = format!("{number}. {name}");
        let row = Row {
            key: placed.entity().to_string().into(),
            named: named.clone(),
            number,
            count: lyrics.sequence.len(),
        };
        let removed = named.clone();
        let actions = self.row_buttons(
            &row,
            Availability::Available,
            look,
            move |planner: &mut Self, up, _, cx| {
                let step = if up { Step::Up } else { Step::Down };
                planner.change_lyrics(id, |lyrics| lyrics.move_occurrence(placed, step), cx)
            },
            move |planner: &mut Self, window, cx| {
                planner.stop_singing(id, placed, &removed, window, cx);
            },
            cx,
        );
        let selector = format!("song-row-{named}");
        let mut frame = self.row_frame(&row.key, selector, named.clone(), look);
        if first == at {
            let words = self.input(
                Slot::Words(id, of),
                section.lyrics.clone(),
                format!("song-words-{}", of.entity()).into(),
                format!("Words of {name}"),
                look,
                window,
                cx,
            );
            // The title Cue is number 0.
            let slides = self.editors.slides.pictures(
                number,
                &section_keys(section),
                "This section has no words.",
                move |slide| format!("Slide {slide} of {named}"),
                None,
                look.environment,
            );
            let beside = div()
                .flex()
                .flex_wrap()
                .items_start()
                .w_full()
                .gap(look.size(tokens::spacing::RELATED))
                .child(div().flex_1().min_w(look.size(WORDS_WIDTH)).child(words))
                .child(slides);
            frame = frame.child(beside);
        }
        if times > 1 {
            let said = match first == at {
                true => format!("Sung {times} times. A change to these words changes them all."),
                false => format!("The same words as {}. {name}.", first + 1),
            };
            let selector = format!("song-shared-{number}-{said}");
            let shared = look.meta(said).debug_selector(move || selector);
            let planner = cx.weak_entity();
            let key = SharedString::from(format!("song-fork-{}", placed.entity()));
            let button = Button::new(key.clone(), "Edit this occurrence only", look.environment)
                .name(format!("Edit this occurrence only: {number}. {name}"))
                .on_surface(look.surface())
                .on_activate(move |window, cx| {
                    let _ = planner.update(cx, |planner, cx| {
                        planner.sing_apart(id, placed, window, cx);
                    });
                });
            let button = div()
                .debug_selector(move || format!("song-fork-{number}"))
                .child(button);
            let button = self.part(key, look, div().flex().child(button), cx);
            frame = frame.child(shared).child(button);
        }
        Some(frame.child(actions).into_any_element())
    }

    /// **Edit this occurrence only**: the keyboard goes to its own words.
    fn sing_apart(
        &mut self,
        id: MassItemId,
        occurrence: OccurrenceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let own = SectionId::from_entity(fresh_entity());
        // Its button goes with it.
        window.focus(&self.panes().middle_focus().clone(), cx);
        if self.change_lyrics(id, |lyrics| fork(lyrics, occurrence, own), cx) {
            self.editors.focus_next = Some(Slot::Words(id, own));
            cx.notify();
        }
    }

    fn sing_again(&mut self, id: MassItemId, section: SectionId, cx: &mut Context<Self>) {
        let occurrence = OccurrenceId::from_entity(fresh_entity());
        self.change_lyrics(
            id,
            |lyrics| lyrics.insert_occurrence(occurrence, section, None),
            cx,
        );
        cx.notify();
    }

    /// Removes one occurrence and never its section; its toast has **Undo**.
    fn stop_singing(
        &mut self,
        id: MassItemId,
        occurrence: OccurrenceId,
        named: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Its button goes with it.
        window.focus(&self.panes().middle_focus().clone(), cx);
        let remove = |lyrics: &mut ArrangementLyrics| lyrics.remove_occurrence(occurrence);
        let Some(next) = self.with_lyrics(id, remove, cx) else {
            return;
        };
        let done = format!("Removed {named} from the order. Its words are kept.");
        self.commit_undoably(next, done.into(), None, RETRY_BEFORE_CHOICE, cx);
    }
}

#[cfg(test)]
mod tests {
    use domain::song_library::{OccurrenceDraft, SectionDraft};

    use super::*;

    fn section() -> SectionId {
        SectionId::from_entity(fresh_entity())
    }

    #[test]
    fn a_second_fork_leaves_the_name_of_the_first_as_it_was() {
        let (chorus, bridge, one, two) = (section(), section(), section(), section());
        let sung = || OccurrenceDraft::new(OccurrenceId::from_entity(fresh_entity()), chorus);
        let mut lyrics = ArrangementLyrics {
            sections: vec![
                SectionDraft::labeled(chorus, "Chorus", "Gloria"),
                SectionDraft::labeled(bridge, "Bridge", "Amen"),
            ],
            sequence: vec![sung(), sung(), sung()],
        };
        let placed: Vec<_> = lyrics.sequence.iter().map(|held| held.id).collect();
        fork(&mut lyrics, placed[1], one).expect("fork");
        fork(&mut lyrics, placed[2], two).expect("fork");
        let ids: Vec<_> = lyrics.sections.iter().map(|held| held.id).collect();
        assert_eq!(ids, [chorus, one, two, bridge]);
        assert_eq!(
            section_names(&lyrics),
            ["Chorus", "Chorus (2)", "Chorus (3)", "Bridge"]
        );
    }
}
