//! **Choose a Song**: the slideover that searches the Song Library and takes
//! one Arrangement for a Song item. Marking a row changes nothing.

use std::collections::{BTreeSet, HashSet};

use domain::{
    identity::{ArrangementId, ChoirId, MassItemId},
    mass_planning::{ChosenSong, ItemContent, OnLocalContent},
    pagination::SlideKind,
    song_library::{FilterValue, LibraryQuery, SongLibrary, search},
};
use gpui::{
    AnyElement, App, Context, Div, KeyDownEvent, ParentElement, SharedString, Styled, Subscription,
    WeakEntity, Window, canvas, div, prelude::*,
};
use ui::{
    environment::UiEnvironment,
    overlay::{Overlay, OverlayHost},
    primitives::{
        Availability,
        button::Button,
        field::{Field, FieldEvent, FieldState},
        list::ListRow,
    },
};

use super::{
    Planner,
    song::{held, sung, title_key},
};
use crate::{
    library::slides::{SlideKey, Slides},
    masses::editing::StructureEditor as _,
    songs::{
        LibraryState,
        arrangement_details::{chip, chip_row},
        search_box::{Reveal, in_surface},
    },
    three_panes::Look,
};

/// Rows listed at once, so drawing does not grow with the Library.
const SHOWN_OFFERS: usize = 30;

/// One Arrangement the picker lists.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct Offer {
    arrangement: ArrangementId,
    title: String,
    detail: String,
}

/// The chips that hide every Arrangement that would match.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Hiding {
    Language(usize),
    Choir(usize),
    Both(usize),
}

/// The picker that is up.
pub(super) struct Picking {
    item: MassItemId,
    /// The slideover, to close it once the choice is made.
    surface: usize,
    field: FieldState,
    /// The Mass's language and Choir, which the chips narrow to.
    language: String,
    choir: Option<ChoirId>,
    only_language: bool,
    only_choir: bool,
    offers: Vec<Offer>,
    /// How many match, of which only the first are listed.
    matching: usize,
    hiding: Option<Hiding>,
    /// Whether the item had a Song when the picker opened.
    changing: bool,
    current: Option<ArrangementId>,
    marked: Option<ArrangementId>,
    preview: Slides,
    /// Set by a key that moved the mark, so its row is scrolled into view.
    reveal: bool,
    _typed: Subscription,
}

fn query(typed: &str, language: Option<&str>, choir: Option<ChoirId>) -> LibraryQuery {
    let language = language.map(|held| FilterValue::Is(held.to_owned()));
    LibraryQuery {
        text: typed.to_owned(),
        languages: language.into_iter().collect(),
        choirs: choir.map(FilterValue::Is).into_iter().collect(),
        occasions: BTreeSet::new(),
        include_archived: false,
    }
}

/// The Arrangements that match, those in `language` first and then as the
/// Songs search ranks them: the first of them, and how many there are.
/// Archived ones are not offered.
fn offered(library: &SongLibrary, query: &LibraryQuery, language: &str) -> (Vec<Offer>, usize) {
    let hits = search(library, query);
    let found = hits.iter().flat_map(|hit| &hit.matching_arrangements);
    let found = found.filter_map(|id| library.arrangement(*id).ok());
    let (mut first, rest): (Vec<_>, Vec<_>) =
        found.partition(|held| held.languages().iter().any(|held| held == language));
    first.extend(rest);
    let matching = first.len();
    let offers = first.into_iter().take(SHOWN_OFFERS).filter_map(|held| {
        let song = library.song(held.song()).ok()?;
        let choirs: Vec<_> = held.choirs().iter().copied().collect();
        let mut detail = library.derived_label(held.languages(), &choirs);
        if let Some(title) = held.title() {
            detail = format!("{title} \u{b7} {detail}");
        }
        Some(Offer {
            arrangement: held.id(),
            title: song.title().to_owned(),
            detail,
        })
    });
    (offers.collect(), matching)
}

/// Which chips to clear to see a match, when they leave none.
fn hiding(
    library: &SongLibrary,
    typed: &str,
    language: Option<&str>,
    choir: Option<ChoirId>,
) -> Option<Hiding> {
    let count = |language, choir| {
        let hits = search(library, &query(typed, language, choir));
        hits.iter()
            .map(|hit| hit.matching_arrangements.len())
            .sum::<usize>()
    };
    if (language.is_none() && choir.is_none()) || count(language, choir) > 0 {
        return None;
    }
    if language.is_some() {
        let found = count(None, choir);
        if found > 0 {
            return Some(Hiding::Language(found));
        }
    }
    if choir.is_some() {
        let found = count(language, None);
        if found > 0 {
            return Some(Hiding::Choir(found));
        }
    }
    let found = count(None, None);
    (found > 0).then_some(Hiding::Both(found))
}

impl Planner {
    pub(super) fn open_song_picker(
        &mut self,
        id: MassItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let content = self.draft().session.read(cx).content();
        let Some(item) = content.sections.item(id) else {
            return;
        };
        let changing = matches!(
            item.content(),
            ItemContent::Song(content) if content.song.is_some()
        );
        let described = format!("For {}", item.title().for_operator());
        let language = content.language.clone();
        let choir = content.details.choir;
        let current = item.arrangement();
        let field = FieldState::new(window, cx);
        let planner = cx.weak_entity();
        let typed = field.subscribe(cx, move |event, cx| {
            if event == FieldEvent::Changed {
                let _ = planner.update(cx, |planner, cx| {
                    planner.offer_songs(cx);
                    cx.notify();
                });
            }
        });
        let title = match changing {
            true => "Change Song or Arrangement",
            false => "Choose a Song",
        };
        let overlay = slideover(title, described, cx.weak_entity(), self.overlays().clone());
        let surface = self.overlays().clone().open(overlay, window, cx);
        field.focus(window, cx);
        self.editors.song.picking = Some(Picking {
            item: id,
            surface,
            field,
            language,
            choir,
            only_language: false,
            only_choir: false,
            offers: Vec::new(),
            matching: 0,
            hiding: None,
            changing,
            current,
            marked: current,
            preview: Slides::default(),
            reveal: false,
            _typed: typed,
        });
        self.offer_songs(cx);
        cx.notify();
    }

    /// Lists what the picker offers now. The mark stays where it was put.
    pub(super) fn offer_songs(&mut self, cx: &App) {
        let library = self.library().read(cx).library();
        let Some(picking) = &mut self.editors.song.picking else {
            return;
        };
        let typed = picking.field.value(cx);
        let language = picking.only_language.then_some(picking.language.as_str());
        let choir = picking.choir.filter(|_| picking.only_choir);
        let asked = query(&typed, language, choir);
        (picking.offers, picking.matching) = offered(library, &asked, &picking.language);
        picking.hiding = hiding(library, &typed, language, choir);
    }

    /// What the button says, and whether it takes anything.
    fn song_commit_label(&self) -> (&'static str, bool) {
        let Some(picking) = &self.editors.song.picking else {
            return ("Choose this arrangement", false);
        };
        if picking.marked.is_some() && picking.marked == picking.current {
            return ("Already in use", false);
        }
        let label = match picking.changing {
            true => "Change to this arrangement",
            false => "Choose this arrangement",
        };
        (label, picking.marked.is_some())
    }

    /// Takes the marked Arrangement, asking first when words the item holds
    /// would go. Answers the slideover to close now, when it is taken.
    fn commit_song(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        if !self.song_commit_label().1 {
            return None;
        }
        let picking = self.editors.song.picking.as_ref()?;
        let (id, surface, marked) = (picking.item, picking.surface, picking.marked?);
        let content = self.draft().session.read(cx).content();
        let words = match content.sections.item(id)?.content() {
            ItemContent::Song(content) => {
                content.song.as_ref().and_then(ChosenSong::lyrics).is_some()
            }
            _ => return None,
        };
        if !words {
            self.take_song(id, marked, OnLocalContent::Refuse, cx);
            return Some(surface);
        }
        let planner = cx.weak_entity();
        let host = self.overlays().clone();
        let dialog = Overlay::dialog("Discard this Mass\u{2019}s words?")
            .description(
                "The copy or lyrics this item holds for this Mass are dropped. Undo brings \
                 them back.",
            )
            .primary("Discard and continue", move |window, cx| {
                let _ = planner.update(cx, |planner, cx| {
                    planner.take_song(id, marked, OnLocalContent::Discard, cx);
                });
                // After the dialog has given the keyboard back.
                let host = host.clone();
                window.defer(cx, move |window, cx| host.close(surface, window, cx));
            })
            .secondary("Keep them", |_, _| {});
        self.overlays().clone().open(dialog, window, cx);
        None
    }

    fn take_song(
        &mut self,
        id: MassItemId,
        arrangement: ArrangementId,
        local: OnLocalContent,
        cx: &mut Context<Self>,
    ) {
        self.act(
            move |plans, plan, next| {
                plans.choose_arrangement(plan, next, id, Some(arrangement), local)
            },
            cx,
        );
    }

    fn mark_song(&mut self, arrangement: ArrangementId, cx: &mut Context<Self>) {
        if let Some(picking) = &mut self.editors.song.picking {
            picking.marked = Some(arrangement);
            cx.notify();
        }
    }

    /// The mark moves one row with **Up** and **Down**.
    fn step_song(&mut self, down: bool, cx: &mut Context<Self>) {
        let Some(picking) = &mut self.editors.song.picking else {
            return;
        };
        let count = picking.offers.len();
        let marked = picking.marked;
        let at = picking
            .offers
            .iter()
            .position(|offer| Some(offer.arrangement) == marked);
        let next = match at {
            _ if count == 0 => return,
            Some(at) if down => (at + 1) % count,
            Some(at) => (at + count - 1) % count,
            None => 0,
        };
        picking.marked = picking.offers.get(next).map(|offer| offer.arrangement);
        picking.reveal = true;
        cx.notify();
    }

    fn narrow_songs(&mut self, apply: impl FnOnce(&mut Picking), cx: &mut Context<Self>) {
        if let Some(picking) = &mut self.editors.song.picking {
            apply(picking);
            self.offer_songs(cx);
            cx.notify();
        }
    }

    /// The marked Arrangement, shown as the item would sing it.
    fn song_preview(&mut self, look: Look, cx: &mut Context<Self>) -> Option<Div> {
        let picking = self.editors.song.picking.as_ref()?;
        let marked = picking.marked?;
        let content = self.draft().session.read(cx).content();
        let item = content.sections.item(picking.item)?.clone();
        let ItemContent::Song(song) = item.content() else {
            return None;
        };
        let found = held(self.library().read(cx).library(), marked)?;
        let parts = sung(&found.lyrics);
        let names: Vec<_> = parts.iter().map(|(name, _)| name.as_str()).collect();
        let names = names.join(" \u{b7} ");
        // Another Song drops what was written for the one before it.
        let kept =
            (picking.current.is_none() && song.song.is_none()) || Some(marked) == picking.current;
        let own = &song.identification;
        let title = own.title.clone().filter(|_| kept);
        let credits = own.credits.clone().filter(|_| kept);
        let head = own.shown.then(|| {
            title_key(
                title.unwrap_or_else(|| found.title.clone()),
                credits.or_else(|| found.credits.clone()),
            )
        });
        let first = parts.iter().find_map(|(_, keys)| keys.first().cloned());
        let keys: Vec<SlideKey> = head.into_iter().chain(first).collect();
        let wanted: HashSet<SlideKey> = keys.iter().cloned().collect();
        if let Some(theme) = self.drawn_theme(&item, cx) {
            let slides: fn(&mut Self) -> &mut Slides = |planner| {
                // Called only while the picker is up, which holds them.
                match &mut planner.editors.song.picking {
                    Some(picking) => &mut picking.preview,
                    None => &mut planner.editors.slides,
                }
            };
            if let Some(picking) = &mut self.editors.song.picking {
                picking
                    .preview
                    .request_in(SlideKind::Lyrics, &wanted, theme, slides, cx);
            }
        }
        let picking = self.editors.song.picking.as_ref()?;
        let slides = picking.preview.pictures(
            0,
            &keys,
            "No words yet.",
            |slide| format!("Preview slide {slide}"),
            None,
            look.environment,
        );
        let heading = format!("{} \u{b7} {}", found.title, found.label);
        let selector = format!("song-preview-{heading}");
        Some(
            look.stack()
                .child(look.strong(heading).debug_selector(move || selector))
                .child(look.meta(names))
                .child(slides),
        )
    }

    fn song_picker_body(
        &mut self,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = Look::overlay(environment);
        let preview = self.song_preview(look, cx);
        let moved = self.editors.song.picking.as_mut();
        let moved = moved.is_some_and(|picking| std::mem::take(&mut picking.reveal));
        let reveal = moved.then(|| in_surface(self.overlays().clone()));
        let state = self.library().read(cx).state().clone();
        let library = self.library().read(cx).library();
        let Some(picking) = &self.editors.song.picking else {
            return div().into_any_element();
        };
        let choir = picking.choir.and_then(|id| library.choir(id).ok());
        let choir = choir.map(|choir| choir.name().to_owned());
        let planner = cx.weak_entity();
        let search = Field::new("song-search", "Search Songs", &picking.field, environment)
            .placeholder("Search Songs and composers")
            .label_hidden()
            .on_surface(look.surface());
        let mut chips = vec![narrowing(
            "song-only-language",
            format!("{} only", picking.language),
            picking.only_language,
            environment,
            &planner,
            |picking| picking.only_language = !picking.only_language,
        )];
        chips.extend(choir.as_ref().map(|name| {
            narrowing(
                "song-only-choir",
                format!("{name} only"),
                picking.only_choir,
                environment,
                &planner,
                |picking| picking.only_choir = !picking.only_choir,
            )
        }));
        let rows = song_rows(picking, reveal, look, &planner);
        let mut body = look
            .column()
            .child(
                div()
                    .debug_selector(|| "song-picker-search".into())
                    .child(search),
            )
            .child(chip_row(environment).children(chips))
            .children(preview)
            .child(div().flex().flex_col().w_full().children(rows));
        if picking.matching > picking.offers.len() {
            let said = format!(
                "The first {} of {} are listed. Search to find the others.",
                picking.offers.len(),
                picking.matching
            );
            body = body.child(look.meta(said));
        }
        if picking.offers.is_empty() {
            let choir = choir.unwrap_or_default();
            let (said, clear) = match (&state, picking.hiding) {
                (LibraryState::Loading, _) => ("Reading the Library\u{2026}".to_owned(), None),
                (LibraryState::Unavailable(_), _) => {
                    ("The Library couldn\u{2019}t be read.".to_owned(), None)
                }
                (_, Some(Hiding::Language(found))) => (
                    format!(
                        "\u{201c}{} only\u{201d} hides {}.",
                        picking.language,
                        matches_of(found)
                    ),
                    Some("Show every language"),
                ),
                (_, Some(Hiding::Choir(found))) => (
                    format!("\u{201c}{choir} only\u{201d} hides {}.", matches_of(found)),
                    Some("Show every Choir"),
                ),
                (_, Some(Hiding::Both(found))) => (
                    format!("The two filters hide {}.", matches_of(found)),
                    Some("Clear both filters"),
                ),
                (LibraryState::Ready, None) => {
                    ("No Arrangement in the Library matches.".to_owned(), None)
                }
            };
            let selector = format!("song-none-{said}");
            body = body.child(look.meta(said).debug_selector(move || selector));
            if let (Some(label), Some(hiding)) = (clear, picking.hiding) {
                let planner = planner.clone();
                let button = Button::new("song-clear-filters", label, environment)
                    .on_surface(look.surface())
                    .on_activate(move |_, cx| {
                        let _ = planner.update(cx, |planner, cx| {
                            planner.narrow_songs(
                                |picking| {
                                    picking.only_language &= matches!(hiding, Hiding::Choir(_));
                                    picking.only_choir &= matches!(hiding, Hiding::Language(_));
                                },
                                cx,
                            );
                        });
                    });
                body = body.child(div().flex().child(button));
            }
        }
        body.on_key_down(cx.listener(|planner, event: &KeyDownEvent, _, cx| {
            let key = event.keystroke.key.as_str();
            if event.keystroke.modifiers.modified() || !matches!(key, "up" | "down") {
                return;
            }
            planner.step_song(key == "down", cx);
            cx.stop_propagation();
        }))
        .into_any_element()
    }
}

fn song_rows(
    picking: &Picking,
    mut reveal: Option<Reveal>,
    look: Look,
    planner: &WeakEntity<Planner>,
) -> Vec<Div> {
    let rows = picking.offers.iter().enumerate().map(|(at, offer)| {
        let arrangement = offer.arrangement;
        let marked = picking.marked == Some(arrangement);
        let mut detail = offer.detail.clone();
        if picking.current == Some(arrangement) {
            detail.push_str(" \u{b7} Current");
        }
        let id = SharedString::from(format!("song-offer-{}", arrangement.entity()));
        let planner = planner.clone();
        let row = ListRow::new(id, offer.title.clone(), look.environment)
            .detail(detail)
            .selected(marked)
            .on_surface(look.surface())
            .on_activate(move |_, cx| {
                let _ = planner.update(cx, |planner, cx| planner.mark_song(arrangement, cx));
            });
        let follow = marked.then(|| reveal.take()).flatten().map(|reveal| {
            canvas(
                move |bounds, window, cx| reveal(bounds, window, cx),
                |_, (), _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        });
        div()
            .debug_selector(move || format!("song-offer-{at}"))
            .relative()
            .w_full()
            .child(row)
            .children(follow)
    });
    rows.collect()
}

fn matches_of(found: usize) -> String {
    match found {
        1 => "1 matching Arrangement".to_owned(),
        _ => format!("{found} matching Arrangements"),
    }
}

/// A filter chip of the picker.
fn narrowing(
    key: &'static str,
    label: String,
    on: bool,
    environment: UiEnvironment,
    planner: &WeakEntity<Planner>,
    flip: fn(&mut Picking),
) -> Div {
    let planner = planner.clone();
    let button = chip(key, label, on, environment, move |_, cx| {
        let _ = planner.update(cx, |planner, cx| planner.narrow_songs(flip, cx));
    });
    div().debug_selector(move || key.into()).child(button)
}

/// The slideover. Its content and button are asked of the planner each frame.
fn slideover(
    title: &'static str,
    described: String,
    planner: WeakEntity<Planner>,
    host: OverlayHost,
) -> Overlay {
    let (body, gate, named) = (planner.clone(), planner.clone(), planner.clone());
    let (submit, closed) = (planner.clone(), planner);
    Overlay::slideover(title)
        .description(described)
        .body(move |environment, _, cx| {
            body.update(cx, |planner, cx| planner.song_picker_body(environment, cx))
                .unwrap_or_else(|_| div().into_any_element())
        })
        .primary_gated(
            "Choose this arrangement",
            move |cx| {
                let ready = gate
                    .upgrade()
                    .is_some_and(|held| held.read(cx).song_commit_label().1);
                match ready {
                    true => Availability::Available,
                    false => Availability::Disabled,
                }
            },
            move |window, cx| {
                let taken = submit.update(cx, |planner, cx| planner.commit_song(window, cx));
                if let Ok(Some(surface)) = taken {
                    host.close(surface, window, cx);
                }
            },
        )
        .primary_named(move |cx| {
            let held = named.upgrade();
            held.map_or("Choose this arrangement", |held| {
                held.read(cx).song_commit_label().0
            })
            .into()
        })
        .secondary("Cancel", |_, _| {})
        .on_close(move |_, cx| {
            let _ = closed.update(cx, |planner, cx| {
                planner.editors.song.picking = None;
                cx.notify();
            });
        })
}
