//! The Cues the Inspector walks: listed from the plan as it is held, with what
//! readiness has read. Nothing is drawn here.

use domain::{
    identity::{MassItemId, MassPlanId, OccurrenceId, ThemeId},
    mass_planning::{
        CueOutput, CuePart, CuePlace, Gap, MassPlan, MassPlans, Outcome, PlanCue, PlanItem,
        Projected, SlidePosition, ThemeOwner, ThemeSource, ThemeState, TitleAppearance,
        UnavailableReason,
    },
    private_text::PrivateText,
    reusable_content::{PresentationFinding, ResponseFinding},
    themes::Background,
};
use rendering::{ResolvedTheme, divide, resolve_theme};

use super::Scope;
use crate::{
    library::responses_prayers::prompt_speaker,
    masses::{
        readiness::Snapshot,
        slides::{Content, OnePicture, content, over_background},
    },
    themes::library::store::specimen_content,
};

/// The kind of what stands in for the Slides a Mass has none of.
pub(super) const SAMPLE: &str = "Sample";
/// The kind of a Cue that is a prompt for the operator.
pub(super) const PROMPT: &str = "Private prompt";

/// What the congregation sees of one Cue.
pub(super) enum Shown {
    Slide(Content),
    Black,
    /// The screen stays as it is.
    Wait,
    /// Why it can't be shown.
    Unavailable(String),
    /// Its Library content is not read yet.
    Loading,
}

/// One Cue, or one piece of a text too tall for a single Slide.
pub(super) struct Entry {
    pub(super) place: CuePlace,
    /// What it is called.
    pub(super) kind: &'static str,
    pub(super) shown: Shown,
    /// Words for the operator only. They stay private until drawn as interface
    /// text.
    pub(super) private: Option<PrivateText>,
    /// What those words are.
    pub(super) lead: &'static str,
}

/// The Theme the Slides of the list are drawn in.
pub(super) struct ThemeLine {
    pub(super) id: ThemeId,
    pub(super) name: String,
    /// Chosen for this item or title Cue, not the Mass Theme.
    pub(super) own: bool,
    /// The chosen Theme can't be used, and another is drawn.
    pub(super) unusable: bool,
    /// The background of a title Cue that has its own.
    pub(super) over: Option<Background>,
}

/// The Cues of one item, of the title Cue, or of a whole Mass.
pub(super) struct List {
    pub(super) entries: Vec<Entry>,
    /// Where a walk that is new starts.
    pub(super) start: usize,
    /// Why there is no Cue, when there is none.
    pub(super) none: &'static str,
    pub(super) theme: Option<ThemeLine>,
}

/// What stands in the frame's place for one Cue.
pub(super) enum Screen<'a> {
    /// The Slide of the Cue at this place, which is an earlier one for a Wait.
    Slide(CuePlace, &'a Content),
    Black,
    /// A Wait with nothing of the item before it.
    AsItIs,
    Cannot(&'a str),
    Loading,
}

/// One Cue of an item, as the editors list it.
pub(in crate::masses) struct CueRow {
    pub(in crate::masses) place: CuePlace,
    pub(in crate::masses) kind: &'static str,
    /// The congregation sees nothing of it.
    pub(in crate::masses) operator: bool,
    /// What it shows, or why it can't be shown.
    pub(in crate::masses) shown: String,
    /// The words of a Cue that is the operator's.
    pub(in crate::masses) private: Option<PrivateText>,
}

impl CueRow {
    /// The occurrence of a section of a Song it is in.
    pub(in crate::masses) fn occurrence(&self) -> Option<OccurrenceId> {
        match self.place {
            CuePlace::Item {
                part: CuePart::Occurrence(id),
                ..
            } => Some(id),
            _ => None,
        }
    }

    /// The first line of its words, as interface text.
    pub(in crate::masses) fn first(&self) -> &str {
        let words = self.private.as_ref();
        let words = words.map_or(self.shown.as_str(), PrivateText::for_operator);
        let mut lines = words.lines().map(str::trim);
        lines.find(|line| !line.is_empty()).unwrap_or_default()
    }

    /// What is announced for it as the Cue `number`.
    pub(in crate::masses) fn spoken(&self, number: usize) -> String {
        let operator = if self.operator { ", Operator only" } else { "" };
        let named = format!("Cue {number} \u{b7} {}{operator}", self.kind);
        match self.first() {
            "" => named,
            first => format!("{named}: {first}"),
        }
    }
}

impl Entry {
    /// Whether it is the operator's: a prompt, a Wait, a Hold or a Blackout.
    pub(super) fn is_operators(&self) -> bool {
        matches!(self.shown, Shown::Black | Shown::Wait)
    }

    fn row(&self) -> CueRow {
        let shown = match &self.shown {
            Shown::Slide(content) => {
                let texts = [
                    Some(content.body.as_str()),
                    content.header.as_deref(),
                    content.footer.as_deref(),
                ];
                let mut texts = texts.into_iter().flatten();
                texts.find(|text| !text.trim().is_empty())
            }
            Shown::Unavailable(why) => Some(why.as_str()),
            Shown::Black | Shown::Wait | Shown::Loading => None,
        };
        let operator = self.is_operators();
        CueRow {
            place: self.place,
            kind: self.kind,
            operator,
            shown: shown.unwrap_or_default().to_owned(),
            // A Slide may have words for the operator too; its row says what
            // is shown.
            private: self.private.clone().filter(|_| operator),
        }
    }
}

impl List {
    pub(super) fn rows(&self) -> Vec<CueRow> {
        self.entries.iter().map(Entry::row).collect()
    }

    /// Whether its Cues wait for Library content that is not read yet.
    pub(super) fn is_loading(&self) -> bool {
        let mut entries = self.entries.iter();
        !self.entries.is_empty() && entries.all(|entry| matches!(entry.shown, Shown::Loading))
    }

    pub(super) fn places(&self) -> Vec<CuePlace> {
        self.entries.iter().map(|entry| entry.place).collect()
    }

    /// What the congregation has in front of it at the Cue at `at`.
    pub(super) fn screen(&self, at: usize) -> Option<Screen<'_>> {
        Some(match &self.entries.get(at)?.shown {
            Shown::Slide(content) => Screen::Slide(self.entries.get(at)?.place, content),
            Shown::Black => Screen::Black,
            Shown::Unavailable(why) => Screen::Cannot(why),
            Shown::Loading => Screen::Loading,
            Shown::Wait => {
                let mut earlier = self.entries.iter().take(at).rev();
                match earlier.find(|entry| !matches!(entry.shown, Shown::Wait)) {
                    Some(Entry {
                        shown: Shown::Slide(content),
                        place,
                        ..
                    }) => Screen::Slide(*place, content),
                    Some(Entry {
                        shown: Shown::Loading,
                        ..
                    })
                    | None => Screen::AsItIs,
                    // A checkpoint, a prompt or a Cue that can't be shown
                    // leaves the screen black.
                    Some(_) => Screen::Black,
                }
            }
        })
    }
}

/// Lists the Cues of `scope`, in the order they are presented. `None` when the
/// plan has no such item. It shapes text, so it runs off the GPUI thread.
pub(super) fn list(
    plans: &MassPlans,
    plan: MassPlanId,
    scope: Scope,
    snapshot: &Snapshot,
) -> Option<List> {
    let stored = plans.plan(plan).ok()?;
    let library = snapshot.library();
    let (cues, owner, none, unread) = match scope {
        Scope::Item(id) => {
            let item = stored.sections().item(id)?;
            let none = match item.inclusion().effective() {
                Outcome::Omitted => "It is left out of this Mass, so it has no Cues.",
                _ => "It is optional and nothing is chosen, so it has no Cues.",
            };
            let cues = stored.item_cues(id, &library).ok()?;
            let unread = !looked_for(&snapshot.plans, stored, item);
            (cues, ThemeOwner::Item(id), none, unread)
        }
        Scope::Title => {
            let mut cues = plans.cues(plan, &library).ok()?;
            cues.retain(|cue| cue.place == CuePlace::CelebrationTitle);
            let none = "The Celebration title is turned off, so it has no Cue.";
            (cues, ThemeOwner::TitleCue, none, false)
        }
        Scope::Mass { from } => {
            let cues = plans.cues(plan, &library).ok()?;
            return Some(mass_slides(stored, cues, from, snapshot));
        }
    };
    let themes = stored.shown_themes(snapshot.parish_default, |id| snapshot.theme_state(id));
    let chosen = themes.into_iter().find(|(of, _)| *of == owner);
    let theme = chosen.map(|(_, shown)| {
        let over = match &stored.title_cue().appearance {
            TitleAppearance::Background(background) if owner == ThemeOwner::TitleCue => {
                Some(background.clone())
            }
            _ => None,
        };
        ThemeLine {
            id: shown.theme,
            name: snapshot.drawn_theme(shown.theme).name().to_owned(),
            own: shown.source == ThemeSource::Override,
            unusable: matches!(shown.state, ThemeState::Missing | ThemeState::Unreadable),
            over,
        }
    });
    // Only the text's measures are used here, so no picture is read.
    let measured = theme.as_ref().and_then(|line| {
        let theme = over_background(snapshot.drawn_theme(line.id), line.over.as_ref())?;
        Some(resolve_theme(&theme, &OnePicture(None)).theme)
    });
    let mut entries = Vec::new();
    for cue in cues {
        add(&mut entries, cue, measured.as_ref(), unread);
    }
    Some(List {
        entries,
        start: 0,
        none,
        theme,
    })
}

/// The Slides of a Mass that follow its Mass Theme, starting at the item
/// `from`, or a sample when there is none. A Theme is judged on them, so what
/// has a look of its own is left out.
fn mass_slides(
    stored: &MassPlan,
    cues: Vec<PlanCue<'_>>,
    from: Option<MassItemId>,
    snapshot: &Snapshot,
) -> List {
    let shown = stored.shown_themes(snapshot.parish_default, |id| snapshot.theme_state(id));
    let own_picture = matches!(
        stored.title_cue().appearance,
        TitleAppearance::Background(_)
    );
    let follows = |place: &CuePlace| {
        let owner = match place {
            CuePlace::CelebrationTitle if own_picture => return false,
            CuePlace::CelebrationTitle => ThemeOwner::TitleCue,
            CuePlace::Item { item, .. } => ThemeOwner::Item(*item),
        };
        let mut shown = shown.iter();
        shown.any(|(of, shown)| *of == owner && shown.source != ThemeSource::Override)
    };
    let id = stored.details().theme.unwrap_or(snapshot.parish_default);
    let theme = snapshot.drawn_theme(id);
    // Only the text's measures are used here, so no picture is read.
    let measured = resolve_theme(theme, &OnePicture(None)).theme;
    let mut entries = Vec::new();
    for cue in cues {
        if matches!(cue.output, CueOutput::Project(_)) && follows(&cue.place) {
            add(&mut entries, cue, Some(&measured), false);
        }
    }
    let at_item =
        |entry: &Entry| matches!(entry.place, CuePlace::Item { item, .. } if Some(item) == from);
    let start = entries.iter().position(at_item).unwrap_or(0);
    if entries.is_empty() {
        entries.push(Entry {
            place: CuePlace::CelebrationTitle,
            kind: SAMPLE,
            shown: Shown::Slide(sample()),
            private: None,
            lead: "",
        });
    }
    List {
        entries,
        start,
        none: "",
        theme: Some(ThemeLine {
            id,
            name: theme.name().to_owned(),
            own: false,
            unusable: theme.id() != id,
            over: None,
        }),
    }
}

/// What a Theme is shown with where there is no Slide of a Mass.
pub(super) fn sample() -> Content {
    let sample = specimen_content();
    Content {
        kind: sample.kind,
        header: sample.header,
        body: sample.body,
        footer: sample.footer,
        image: None,
    }
}

/// Adds what one Cue of the plan is walked as.
fn add(entries: &mut Vec<Entry>, cue: PlanCue<'_>, theme: Option<&ResolvedTheme>, unread: bool) {
    let part = match cue.place {
        CuePlace::Item { part, .. } => Some(part),
        CuePlace::CelebrationTitle => None,
    };
    let speaker = match cue.output {
        CueOutput::OperatorTrigger { speaker } => Some(speaker),
        _ => None,
    };
    let (kind, shown) = match &cue.output {
        CueOutput::Project(projected) => {
            let kind = projected_kind(projected, part);
            let content = content(projected);
            let pieces = match theme {
                Some(theme) => pieces(cue.place, content, theme),
                None => vec![(cue.place, content)],
            };
            for (place, content) in pieces {
                entries.push(Entry {
                    place,
                    kind,
                    shown: Shown::Slide(content),
                    private: cue.private.cloned(),
                    lead: lead(part, kind),
                });
            }
            return;
        }
        CueOutput::OperatorTrigger { .. } => (PROMPT, Shown::Black),
        CueOutput::Hold => ("Hold", Shown::Black),
        CueOutput::Blackout => ("Blackout", Shown::Black),
        CueOutput::Wait => ("Wait", Shown::Wait),
        CueOutput::Unavailable(UnavailableReason::MissingFromLibrary) if unread => {
            ("Loading", Shown::Loading)
        }
        CueOutput::Unavailable(reason) => ("Unavailable", Shown::Unavailable(why(*reason))),
    };
    entries.push(Entry {
        place: cue.place,
        kind,
        shown,
        private: cue.private.cloned(),
        lead: speaker.map_or_else(|| lead(part, kind), prompt_speaker),
    });
}

/// The Slides one Cue's content is drawn as, each counted in its place: a text
/// too tall for one is divided as the readiness check divides it.
fn pieces(place: CuePlace, content: Content, theme: &ResolvedTheme) -> Vec<(CuePlace, Content)> {
    let divided = divide(&content.template(|_| None), theme);
    divided
        .into_iter()
        .enumerate()
        .map(|(piece, divided)| {
            let place = match place {
                CuePlace::Item { item, part, slide } => CuePlace::Item {
                    item,
                    part,
                    slide: SlidePosition { piece, ..slide },
                },
                CuePlace::CelebrationTitle => place,
            };
            let content = Content {
                body: divided.body,
                ..content.clone()
            };
            (place, content)
        })
        .collect()
}

/// Whether the read behind `read` asked the Library for what `item` links.
/// Until one has, content it lacks is still loading, not missing.
fn looked_for(read: &MassPlans, held: &MassPlan, item: &PlanItem) -> bool {
    if let Some(arrangement) = item.arrangement() {
        return read.plans().any(|plan| {
            let sections = plan.sections().sections().iter();
            let mut items = sections.flat_map(|section| section.items());
            items.any(|other| other.arrangement() == Some(arrangement))
        });
    }
    let Some(entry) = item.linked_entry() else {
        return true;
    };
    let bound = held.bindings().get(&entry);
    read.plans()
        .any(|plan| plan.bindings().get(&entry) == bound)
}

/// Where the walk goes when the Cues were listed again: the same place, else
/// the same part, else the same position, else the last.
pub(super) fn nearest(places: &[CuePlace], was: CuePlace, at: usize) -> usize {
    if let Some(found) = places.iter().position(|place| *place == was) {
        return found;
    }
    if let CuePlace::Item { part, slide, .. } = was {
        let same = || {
            places
                .iter()
                .enumerate()
                .filter_map(move |(at, place)| match place {
                    CuePlace::Item {
                        part: of,
                        slide: other,
                        ..
                    } if *of == part => Some((at, *other)),
                    _ => None,
                })
        };
        // The last Slide of the part before the one that is gone, else its
        // first.
        let before = same().take_while(|(_, other)| *other < slide).last();
        if let Some((found, _)) = before.or_else(|| same().next()) {
            return found;
        }
    }
    at.min(places.len().saturating_sub(1))
}

fn projected_kind(projected: &Projected<'_>, part: Option<CuePart>) -> &'static str {
    match projected {
        Projected::CelebrationTitle { .. } => "Celebration title",
        Projected::SongIdentification { .. } => "Song title",
        Projected::Lyrics { .. } => "Lyrics",
        Projected::Response { .. } => "Response",
        Projected::ReadingIdentification { .. } => "Reading title",
        Projected::ReadingPassage { .. } if matches!(part, Some(CuePart::Verse(_))) => "Verse",
        Projected::ReadingPassage { .. } => "Passage",
        Projected::Psalm { .. } => "Refrain",
        Projected::GeneralText { .. } => "Slide",
        Projected::GeneralImage { .. } => "Picture",
    }
}

/// What the private words of a Cue without a speaker are.
fn lead(part: Option<CuePart>, kind: &'static str) -> &'static str {
    match part {
        // Decision 7: an unprojected verse is the Cantor's.
        Some(CuePart::Verse(_)) => "Cantor, read without being shown",
        Some(CuePart::Passage) => "Read without being shown",
        _ if matches!(kind, "Hold" | "Wait" | "Blackout") => kind,
        _ => "Delivery context",
    }
}

fn why(reason: UnavailableReason) -> String {
    let said = match reason {
        UnavailableReason::Unresolved => "Whether it is in this Mass is not decided yet.",
        UnavailableReason::NothingChosen => "Nothing was chosen or written yet.",
        UnavailableReason::MissingFromLibrary => "It is no longer in the Library.",
        UnavailableReason::Unreadable => "Its Library content can\u{2019}t be read.",
        UnavailableReason::UnknownSection(_) => {
            "The Sequence places a section that no longer exists."
        }
        UnavailableReason::Lacks(gap) => return lacks(gap),
    };
    said.to_owned()
}

fn lacks(gap: Gap) -> String {
    let said = match gap {
        Gap::NoTitle => "It has no title yet.",
        Gap::EmptySequence => "The Sequence is empty.",
        Gap::NoLyrics(_) => "This section has no words.",
        Gap::NoPassage => "The passage is not written yet.",
        Gap::NoRefrain => "The refrain is not written yet.",
        Gap::NoVerses => "No verse is written yet.",
        Gap::BlankVerse { position, .. } => return format!("Verse {} is blank.", position + 1),
        Gap::Response(ResponseFinding::NoExchange) => "It has no exchange yet.",
        Gap::Response(ResponseFinding::BlankResponse(_)) => "The response has no words.",
        Gap::Presentation(PresentationFinding::NoSlide) => "It has no Slide yet.",
        Gap::Presentation(PresentationFinding::BlankBody(_)) => "This Slide has no words.",
        Gap::Presentation(PresentationFinding::NoImage(_)) => "This Slide has no picture.",
        Gap::BlankCue { position, .. } => return format!("Cue {} is blank.", position + 1),
    };
    said.to_owned()
}

#[cfg(test)]
mod tests {
    use domain::{
        identity::{EntityId, MassItemId, PsalmVerseId},
        themes::ordo_black,
    };
    use rendering::TemplateKind;

    use super::*;

    fn place(part: CuePart, slide: usize, piece: usize) -> CuePlace {
        CuePlace::Item {
            item: MassItemId::from_entity(EntityId::from_random_bytes([1; 16])),
            part,
            slide: SlidePosition { slide, piece },
        }
    }

    fn verse(number: u8) -> CuePart {
        let id = PsalmVerseId::from_entity(EntityId::from_random_bytes([number; 16]));
        CuePart::Verse(id)
    }

    fn entry(place: CuePlace, shown: Shown) -> Entry {
        Entry {
            place,
            kind: "",
            shown,
            private: None,
            lead: "",
        }
    }

    fn text(kind: TemplateKind, body: &str) -> Content {
        Content {
            kind,
            header: Some("Header".to_owned()),
            body: body.to_owned(),
            footer: None,
            image: None,
        }
    }

    #[test]
    fn after_an_edit_the_walk_stays_on_its_place_wherever_it_moved() {
        let was = place(CuePart::Passage, 0, 0);
        let places = [place(CuePart::Whole, 0, 0), place(verse(2), 0, 0), was];

        assert_eq!(nearest(&places, was, 0), 2);
    }

    #[test]
    fn a_piece_that_is_gone_gives_the_piece_before_it_in_the_same_part() {
        let places = [
            place(verse(2), 0, 0),
            place(CuePart::Passage, 0, 0),
            place(CuePart::Passage, 0, 1),
            place(verse(3), 0, 0),
        ];

        assert_eq!(nearest(&places, place(CuePart::Passage, 0, 2), 3), 2);
    }

    #[test]
    fn a_part_that_is_gone_gives_the_same_position_and_else_the_last() {
        let places = [place(verse(2), 0, 0), place(verse(3), 0, 0)];
        let gone = place(CuePart::Passage, 0, 0);

        assert_eq!(nearest(&places, gone, 1), 1);
        assert_eq!(nearest(&places, gone, 5), 1);
        assert_eq!(nearest(&[], gone, 5), 0);
    }

    #[test]
    fn a_text_too_tall_for_one_slide_is_repeated_with_each_piece_counted() {
        let theme = resolve_theme(&ordo_black(), &OnePicture(None)).theme;
        let body = "Alleluia sa Dios. ".repeat(60);
        let tall = text(TemplateKind::ReadingPassage, &body);

        let divided = pieces(place(CuePart::Passage, 1, 0), tall, &theme);

        assert!(divided.len() > 1, "{} pieces", divided.len());
        for (piece, (at, content)) in divided.iter().enumerate() {
            assert_eq!(*at, place(CuePart::Passage, 1, piece));
            assert_eq!(content.header.as_deref(), Some("Header"));
            assert!(content.body.len() < body.len());
        }
        let song = text(TemplateKind::Lyrics, &body);
        assert_eq!(pieces(place(CuePart::Passage, 0, 0), song, &theme).len(), 1);
    }

    #[test]
    fn a_wait_shows_what_the_cues_before_it_left_on_the_screen() {
        let slide = || Shown::Slide(text(TemplateKind::Psalm, "Amen"));
        let list = |shown: Vec<Shown>| List {
            entries: shown
                .into_iter()
                .enumerate()
                .map(|(at, shown)| entry(place(CuePart::Whole, at, 0), shown))
                .collect(),
            start: 0,
            none: "",
            theme: None,
        };

        let after_slide = list(vec![slide(), Shown::Wait, Shown::Wait]);
        let first = place(CuePart::Whole, 0, 0);
        assert!(matches!(
            after_slide.screen(2),
            Some(Screen::Slide(at, _)) if at == first
        ));
        let after_hold = list(vec![slide(), Shown::Black, Shown::Wait]);
        assert!(matches!(after_hold.screen(2), Some(Screen::Black)));
        let alone = list(vec![Shown::Wait]);
        assert!(matches!(alone.screen(0), Some(Screen::AsItIs)));
    }
}
