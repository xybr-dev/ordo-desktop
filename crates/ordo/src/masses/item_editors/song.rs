//! The editor of a Song item: the Song and Arrangement it presents, its
//! identification Cue and the sections in the order they are sung. Only words
//! the item holds itself are edited, and the Library is never written.

use std::collections::{HashMap, HashSet};

use domain::{
    identity::{ArrangementId, MassItemId, OccurrenceId, RevisionId, SongId},
    mass_planning::{ChosenSong, Identification, ItemContent, PlanItem, SongContent},
    pagination::{SlideKind, slide_body, slides},
    revisions::RevisionEntity,
    song_library::{ArrangementLyrics, SectionDraft, SongLibrary},
};
use gpui::{
    AnyElement, App, Context, Div, ParentElement, Styled, Subscription, Task, Window, div,
    prelude::*, px, rgb,
};
use ui::{primitives::field::Field, tokens};

use super::{
    Planner, Slot, absent,
    cue_rows::sung_names,
    shown,
    song_picker::Picking,
    song_return::{RETURN, Returning},
    song_words::section_names,
};
use crate::{
    library::{
        binding::Input,
        slides::{SLIDE_WIDTH, SlideKey, Slides},
    },
    masses::{editing::StructureEditor as _, index::LibraryPlace, shared::ask},
    songs::LibraryState,
    three_panes::{Look, PaneOwner as _},
};

/// The latest revision of the Arrangement a copy was made from.
struct Latest {
    of: ArrangementId,
    /// `None` while being read.
    read: Option<Result<RevisionId, ()>>,
    _reading: Task<()>,
}

/// What the pane keeps for Song items.
#[derive(Default)]
pub(super) struct SongState {
    /// Redraws the pane when the Song Library is read or changes.
    watching: Option<Subscription>,
    latest: Option<Latest>,
    pub(super) picking: Option<Picking>,
    pub(super) returning: Option<Returning>,
    /// The read that each item's copy for this Mass waits for.
    pub(super) copying: HashMap<MassItemId, Task<()>>,
}

/// What the Library has of an Arrangement.
pub(super) struct Held {
    song: SongId,
    pub title: String,
    pub credits: Option<String>,
    /// The Arrangement's label.
    pub label: String,
    language: String,
    choirs: String,
    pub lyrics: ArrangementLyrics,
    archived: bool,
}

pub(super) fn held(library: &SongLibrary, id: ArrangementId) -> Option<Held> {
    let arrangement = library.arrangement(id).ok()?;
    let song = library.song(arrangement.song()).ok()?;
    let choirs = arrangement.choirs().iter();
    let mut choirs: Vec<_> = choirs
        .filter_map(|id| library.choir(*id).ok())
        .map(|choir| choir.name())
        .collect();
    choirs.sort_unstable();
    let credits = arrangement.rendition_attribution();
    Some(Held {
        song: song.id(),
        title: song.title().to_owned(),
        credits: credits.or(song.original_attribution()).map(str::to_owned),
        label: library.arrangement_label(id).ok()?,
        language: arrangement.languages().join(", "),
        choirs: match choirs.is_empty() {
            true => "No Choir".to_owned(),
            false => choirs.join(", "),
        },
        lyrics: arrangement.lyrics(),
        archived: arrangement.is_archived() || song.is_archived(),
    })
}

/// What the Slides of a section say.
pub(super) fn section_keys(section: &SectionDraft) -> Vec<SlideKey> {
    let text = &section.lyrics;
    let keys = slides(text).into_iter().map(|slide| SlideKey {
        header: section.label.clone(),
        body: slide_body(text, &slide),
        footer: None,
        picture: None,
        identification: false,
    });
    keys.collect()
}

/// A section as it is sung: its name and what its Slides say.
pub(super) fn sung(lyrics: &ArrangementLyrics) -> Vec<(String, Vec<SlideKey>)> {
    let names = section_names(lyrics);
    let placed = lyrics.sequence.iter().filter_map(|occurrence| {
        let id = occurrence.section;
        let mut sections = lyrics.sections.iter().zip(&names);
        let (section, name) = sections.find(|(section, _)| section.id == id)?;
        Some((name.clone(), section_keys(section)))
    });
    placed.collect()
}

/// What the identification Cue says.
pub(super) fn title_key(title: String, credits: Option<String>) -> SlideKey {
    SlideKey {
        header: None,
        body: title,
        footer: credits,
        picture: None,
        identification: true,
    }
}

/// Whether the identification Cue can be shown, as the Cues of the plan have
/// it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TitleCue {
    Hidden,
    Ready,
    /// A Song written for this Mass, with no title typed.
    Untitled,
    /// The title or credits are the Library's, which is being read.
    Waiting,
    Unreadable,
    Missing,
}

/// `listed` says the Library has the Arrangement. A title and credits both
/// typed for this Mass need nothing of it.
fn title_cue(
    song: &ChosenSong,
    own: &Identification,
    listed: bool,
    state: &LibraryState,
) -> TitleCue {
    if !own.shown {
        return TitleCue::Hidden;
    }
    let named = match song {
        ChosenSong::Own(_) => own.title.is_some(),
        ChosenSong::Library { .. } => listed || (own.title.is_some() && own.credits.is_some()),
    };
    match (named, song, state) {
        (true, ..) => TitleCue::Ready,
        (_, ChosenSong::Own(_), _) => TitleCue::Untitled,
        (_, _, LibraryState::Loading) => TitleCue::Waiting,
        (_, _, LibraryState::Unavailable(_)) => TitleCue::Unreadable,
        (_, _, LibraryState::Ready) => TitleCue::Missing,
    }
}

/// What is true of what the congregation sees of a chosen Song. `lyrics` is
/// `None` when the Library has not given them; nothing is said while it is
/// being read.
fn sees(
    lyrics: Option<&ArrangementLyrics>,
    cue: TitleCue,
    state: &LibraryState,
) -> Option<&'static str> {
    let titled = cue == TitleCue::Ready;
    let Some(lyrics) = lyrics else {
        return match (state, titled) {
            (LibraryState::Loading, _) => None,
            (LibraryState::Unavailable(_), true) => Some(
                "The congregation sees the title Cue but not the words, because the Library \
                 can\u{2019}t be read.",
            ),
            (LibraryState::Unavailable(_), false) => Some(
                "The Library can\u{2019}t be read, so the congregation can\u{2019}t be shown \
                 this Song\u{2019}s words.",
            ),
            (LibraryState::Ready, true) => Some(
                "The congregation sees the title Cue but not the words, which are no longer in \
                 the Library.",
            ),
            (LibraryState::Ready, false) => Some(
                "This Song\u{2019}s words are no longer in the Library, so the congregation \
                 can\u{2019}t be shown them.",
            ),
        };
    };
    let words = sung(lyrics).iter().any(|(_, keys)| !keys.is_empty());
    Some(match (words, cue) {
        (true, TitleCue::Ready) => {
            "The congregation sees the title Cue and then the words, section by section."
        }
        (true, TitleCue::Hidden) => "The congregation sees only the words, with no title Cue.",
        (true, TitleCue::Untitled) => {
            "The congregation sees the words. The title Cue has no title yet, so it can\u{2019}t \
             be shown."
        }
        (true, TitleCue::Waiting) => {
            "The congregation sees the words. The title Cue waits for the Library."
        }
        (true, TitleCue::Unreadable) => {
            "The congregation sees the words. The title Cue can\u{2019}t be shown, because the \
             Library can\u{2019}t be read."
        }
        (true, TitleCue::Missing) => {
            "The congregation sees the words. The title Cue can\u{2019}t be shown, because the \
             Arrangement is no longer in the Library."
        }
        (false, TitleCue::Ready) => {
            "The congregation sees the title Cue. There are no words to show yet."
        }
        (false, _) => "There is nothing for the congregation to see yet.",
    })
}

impl Planner {
    /// The editor, and what each occurrence of a section is called.
    pub(super) fn song_editor(
        &mut self,
        item: &PlanItem,
        content: &SongContent,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Div, Vec<(OccurrenceId, String)>) {
        self.watch_library(cx);
        let id = item.id();
        let moment = content.moment.as_ref();
        let mut part = look
            .stack()
            .children(moment.map(|moment| look.meta(format!("For: {moment}"))));
        let says = |said: &'static str| {
            look.meta(said)
                .debug_selector(move || format!("item-shows-{said}"))
        };
        let editable = self.editable();
        let Some(song) = &content.song else {
            let said = absent(item)
                .unwrap_or("No Song is chosen, so the congregation has nothing to see.");
            let choose = editable.then(|| self.song_button(id, "Choose a Song", look, cx));
            let part = part
                .child(look.strong("No Song chosen yet."))
                .child(says(said))
                .children(choose);
            return (part, Vec::new());
        };

        let library = self.library().read(cx);
        let state = library.state().clone();
        let arrangement = song.arrangement();
        let found = arrangement.and_then(|id| held(library.library(), id));
        let base = match song {
            ChosenSong::Library { copy, .. } => copy.as_ref().map(|copy| copy.base),
            ChosenSong::Own(_) => None,
        };
        let listed = arrangement.filter(|_| found.is_some());
        let changed = base.zip(listed).and_then(|(base, of)| {
            let latest = self.latest_of(of, cx)?;
            Some(latest.map(|latest| latest != base))
        });
        let own = &content.identification;
        let found_title = found.as_ref().map(|found| found.title.clone());
        let found_credits = found.as_ref().and_then(|found| found.credits.clone());
        let title = own.title.clone().or_else(|| found_title.clone());

        let heading = match (song, base) {
            (ChosenSong::Own(_), _) => "Written for this Mass only",
            (_, Some(_)) => "Copied for this Mass, from the Library",
            (_, None) => "From the Library",
        };
        let name = title.clone().unwrap_or_else(|| "Song".to_owned());
        let selector = format!("song-{heading}-{name}");
        part = part
            .child(look.label(heading))
            .child(look.strong(name).debug_selector(move || selector));
        if let Some(found) = &found {
            let language = (!found.language.is_empty()).then_some(&found.language);
            let told = [
                Some(format!("Arrangement: {}", found.label)),
                language.map(|language| format!("Language: {language}")),
                Some(format!("Choir: {}", found.choirs)),
            ];
            part = part.children(told.into_iter().flatten().map(|said| {
                let selector = format!("song-told-{said}");
                look.meta(said).debug_selector(move || selector)
            }));
        }
        let mut notes: Vec<&'static str> = Vec::new();
        match &state {
            _ if arrangement.is_none() => {}
            LibraryState::Loading => notes.push("Reading the Library\u{2026}"),
            LibraryState::Unavailable(_) => notes.push("The Library couldn\u{2019}t be read."),
            LibraryState::Ready if found.is_none() => notes.push(
                "That Arrangement is no longer in the Library. It stays chosen until you change it.",
            ),
            LibraryState::Ready => {}
        }
        if found.as_ref().is_some_and(|found| found.archived) {
            notes.push("It is archived in the Library and still works here.");
        }
        match changed {
            Some(Ok(true)) => {
                notes.push("The Library\u{2019}s Arrangement changed after this copy was made.");
            }
            Some(Err(())) => notes.push(
                "Whether the Library\u{2019}s Arrangement changed since this copy was made \
                 couldn\u{2019}t be read.",
            ),
            Some(Ok(false)) | None => {}
        }
        if base.is_some() && found.is_none() && state != LibraryState::Loading {
            notes.push("This Mass keeps its own copy, as there is nothing to return to.");
        }
        part = part.children(notes.into_iter().map(|note| {
            look.meta(note)
                .debug_selector(move || format!("song-note-{note}"))
                .text_color(rgb(look.palette.warning))
        }));
        let whose = match (song.lyrics(), base) {
            (None, _) => None,
            (Some(_), Some(_)) if !editable => Some("This is this Mass\u{2019}s own copy."),
            (Some(_), Some(_)) => Some(
                "This is this Mass\u{2019}s own copy. What you change here doesn\u{2019}t change \
                 the Library.",
            ),
            (Some(_), None) => Some("These words are only in this Mass, not in the Library."),
        };
        part = part.children(whose.map(|said| {
            look.meta(said)
                .debug_selector(move || format!("song-whose-{said}"))
        }));
        let change = editable.then(|| self.song_button(id, "Change song or arrangement", look, cx));
        let own_copy = match (arrangement, &found) {
            (Some(of), Some(found)) if editable && base.is_none() => {
                let shown = found.lyrics.clone();
                let press =
                    move |planner: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                        planner.customize_song(id, of, shown.clone(), window, cx);
                    };
                Some(self.action("song-customize", "Customize for this Mass", look, press, cx))
            }
            (Some(of), Some(_)) if editable => {
                let press =
                    move |planner: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                        planner.open_return(id, of, window, cx);
                    };
                Some(self.action("song-return", RETURN, look, press, cx))
            }
            _ => None,
        };
        let open = found.as_ref().map(|found| {
            let song = found.song;
            let press = move |_: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                let place = LibraryPlace::Song(song);
                cx.emit(super::OpenInLibrary { place, item: id });
            };
            self.action("song-open", "Open in Library", look, press, cx)
        });
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(look.size(tokens::spacing::RELATED))
            .children(change)
            .children(own_copy)
            .children(open);
        part = part.child(buttons);

        let lyrics = song.lyrics().or(found.as_ref().map(|found| &found.lyrics));
        let names = lyrics.map(sung_names).unwrap_or_default();
        let cue = title_cue(song, own, found.is_some(), &state);
        let said = absent(item).or_else(|| sees(lyrics, cue, &state));
        part = part.children(said.map(says));

        let hints = (found_title, found_credits.clone());
        let identification = self.song_title_cue(id, own, hints, look, window, cx);
        part = part.child(identification);

        let credits = own.credits.clone().or(found_credits);
        let head = title.filter(|_| cue == TitleCue::Ready);
        let mut cards: Vec<(String, Vec<SlideKey>)> = head
            .map(|title| ("Title Cue".to_owned(), vec![title_key(title, credits)]))
            .into_iter()
            .collect();
        let titles = cards.len();
        cards.extend(lyrics.map(sung).unwrap_or_default());
        let held = song.lyrics().filter(|_| editable);
        if cards.is_empty() && held.is_none() {
            return (part, names);
        }
        let wanted: HashSet<SlideKey> = cards.iter().flat_map(|(_, keys)| keys).cloned().collect();
        self.request_song_slides(item, &wanted, cx);
        if held.is_some() {
            // Each section's Slides stand beside its words.
            cards.truncate(titles);
        }
        part = part
            .child(look.strong("Sung in this order"))
            .children(self.theme_note(look))
            .child(self.song_slides(cards, titles, look));
        let words = held.map(|lyrics| self.song_words(id, lyrics, look, window, cx));
        (part.children(words), names)
    }

    fn request_song_slides(
        &mut self,
        item: &PlanItem,
        wanted: &HashSet<SlideKey>,
        cx: &mut Context<Self>,
    ) {
        // While the Theme is read, what is on screen stays.
        if let Some(theme) = self.drawn_theme(item, cx) {
            let slides: fn(&mut Self) -> &mut Slides = |planner| &mut planner.editors.slides;
            let held = &mut self.editors.slides;
            held.request_in(SlideKind::Lyrics, wanted, theme, slides, cx);
        }
    }

    /// Opens the picker. One button for both, so it keeps the keyboard when
    /// the choice is made.
    fn song_button(
        &mut self,
        id: MassItemId,
        label: &'static str,
        look: Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let press = move |planner: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            planner.open_song_picker(id, window, cx);
        };
        self.action("song-pick", label, look, press, cx)
    }

    /// Whether the identification Cue shows, and its title and credits for
    /// this Mass. `own_of_song` is what it says without them.
    fn song_title_cue(
        &mut self,
        id: MassItemId,
        identification: &Identification,
        own_of_song: (Option<String>, Option<String>),
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut part = look.stack().child(look.label("Title Cue"));
        let shown_now = identification.shown;
        if self.editable() {
            let flip = move |planner: &mut Self, cx: &mut Context<Self>| {
                let Some(mut said) = planner.identification(id, cx) else {
                    return;
                };
                said.shown = !said.shown;
                planner.act(
                    move |plans, plan, next| plans.set_identification(plan, next, id, said),
                    cx,
                );
            };
            let label = "Show the title before the words";
            part =
                part.child(self.project_chip("song-title-shown", label, shown_now, look, flip, cx));
        }
        let (title, credits) = own_of_song;
        let fields = [
            (
                Slot::SongTitle(id),
                "song-title",
                "Title for this Mass",
                &identification.title,
                title,
            ),
            (
                Slot::SongCredits(id),
                "song-credits",
                "Credits for this Mass",
                &identification.credits,
                credits,
            ),
        ];
        for (slot, key, label, stored, hint) in fields {
            if !self.editable() {
                let value = stored.clone().or(hint).unwrap_or_default();
                part = part.child(shown(label, value, look));
                continue;
            }
            let stored = stored.clone().unwrap_or_default();
            let (input, _) = self.editors.texts.bind(slot, stored, window, cx);
            if let Input::Line(state) = input {
                let mut field = Field::new(key, label, &state, look.environment)
                    .fill()
                    .joins_pasted_lines()
                    .on_surface(look.surface());
                if let Some(hint) = hint {
                    field = field.placeholder(hint);
                }
                part = part.child(self.part(key, look, div().child(field), cx));
            }
        }
        part
    }

    /// The Slides in the order they are presented. The first `titles` of
    /// `cards` are not sections and are not numbered.
    fn song_slides(&self, cards: Vec<(String, Vec<SlideKey>)>, titles: usize, look: Look) -> Div {
        let cards = cards.into_iter().enumerate().map(|(at, (name, keys))| {
            let named = match at.checked_sub(titles) {
                Some(sung) => format!("{}. {name}", sung + 1),
                None => name,
            };
            let screen = named.clone();
            let slides = self.editors.slides.pictures(
                at,
                &keys,
                "This section has no words.",
                move |slide| format!("Slide {slide} of {screen}"),
                None,
                look.environment,
            );
            let selector = format!("song-card-{named}");
            look.stack()
                .debug_selector(move || selector)
                .w(px(SLIDE_WIDTH))
                .child(look.label(named))
                .child(slides)
        });
        div()
            .flex()
            .flex_wrap()
            .items_start()
            .w_full()
            .gap(look.size(tokens::spacing::GROUP))
            .children(cards)
    }

    fn identification(&self, id: MassItemId, cx: &App) -> Option<Identification> {
        let content = self.draft().session.read(cx).content();
        match content.sections.item(id)?.content() {
            ItemContent::Song(content) => Some(content.identification.clone()),
            _ => None,
        }
    }

    /// Stores the title or credits typed for this Mass; blank shows the Song's
    /// own.
    pub(super) fn song_typed(&mut self, slot: Slot, typed: &str, cx: &mut Context<Self>) {
        let id = slot.item();
        let Some(mut said) = self.identification(id, cx) else {
            return;
        };
        let typed = Some(typed.to_owned());
        if matches!(slot, Slot::SongTitle(_)) {
            said.title = typed;
        } else {
            said.credits = typed;
        }
        self.type_in(
            move |plans, plan, next| plans.set_identification(plan, next, id, said),
            cx,
        );
    }

    fn watch_library(&mut self, cx: &mut Context<Self>) {
        if self.editors.song.watching.is_some() {
            return;
        }
        let library = self.library().clone();
        let watching = cx.observe(&library, |planner, _, cx| {
            planner.editors.song.latest = None;
            planner.offer_songs(cx);
            planner.compare_again(cx);
            cx.notify();
        });
        self.editors.song.watching = Some(watching);
    }

    /// The Arrangement's latest revision, read once: `None` while it is.
    fn latest_of(
        &mut self,
        of: ArrangementId,
        cx: &mut Context<Self>,
    ) -> Option<Result<RevisionId, ()>> {
        if let Some(latest) = &self.editors.song.latest
            && latest.of == of
        {
            return latest.read;
        }
        let slot = self.library().read(cx).storage_slot();
        let asked = ask(&slot, move |storage| {
            storage.latest_revision(RevisionEntity::Arrangement(of))
        });
        let reading = cx.spawn(async move |planner, cx| {
            let read = asked.await.map_err(|error| {
                eprintln!("an Arrangement's revision could not be read: {error}");
            });
            let _ = planner.update(cx, |planner, cx| {
                let held = planner.editors.song.latest.as_mut();
                if let Some(held) = held.filter(|held| held.of == of) {
                    held.read = Some(read);
                    cx.notify();
                }
            });
        });
        self.editors.song.latest = Some(Latest {
            of,
            read: None,
            _reading: reading,
        });
        None
    }
}
