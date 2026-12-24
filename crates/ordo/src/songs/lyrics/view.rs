//! The Lyrics task's own state inside one editor visit: which section is
//! selected, whether the Add section popover is open, and the focus requests
//! the next render applies. Nothing here is content: the words, names and
//! order live in the edit session.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
};

use domain::{identity::SectionId, song_library::ArrangementLyrics};
use gpui::{App, Bounds, FocusHandle, Pixels, SharedString, Subscription, Task};
use rendering::FrameCache;
use ui::{
    overlay::OverlayHost,
    primitives::{field::FieldState, text_area::TextAreaState},
    scroll::Scroll,
};

/// The popover that names a new section.
pub(super) struct AddSection {
    /// The name being typed, prefilled with the suggestion.
    pub name: FieldState,
}

/// What places the caret: its offset, the text, and the width it wraps at.
pub(super) type CaretAt = (usize, SharedString, Pixels);

/// Where an Add section button sat when it was last painted, so the popover
/// can anchor to it.
#[derive(Clone, Default)]
pub(super) struct Anchor(pub Rc<Cell<Bounds<Pixels>>>);

/// How many composed frames the editor keeps for one visit. Every slide of a
/// long Sequence can be on screen at once (Expand all), so the cache must hold
/// what one render asks for or compose would evict its own results and ask
/// again forever. These are logical frames, not rasters.
pub const EDITOR_FRAME_CAPACITY: usize = 512;

/// State of the Lyrics task for one visit.
pub(super) struct LyricsView {
    /// The shell's overlay layer.
    pub overlays: Option<OverlayHost>,
    /// The section the main pane edits.
    pub selected: Option<SectionId>,
    /// The Add section popover, while open.
    pub add: Option<AddSection>,
    /// Focus handle of **Add first section**.
    pub add_first: FocusHandle,
    /// Focus **Add first section** at the next render.
    pub focus_add_first: bool,
    /// One focus handle per section row, so focus stays on a moved row.
    pub rows: HashMap<SectionId, FocusHandle>,
    /// Where the head's **Add section** button sits.
    pub head_anchor: Anchor,
    /// Where **Add first section** sits.
    pub empty_anchor: Anchor,
    /// Set when the session replaced the content (Undo, Redo, leave): views
    /// reload their fields at the next render.
    pub reload: bool,
    /// Set when the lyric editor should take focus at the next render.
    pub focus_area: bool,
    /// The lyric editor, made once the first section is shown.
    pub area: Option<TextAreaState>,
    /// The section whose lyrics the editor holds now.
    pub shown: Option<SectionId>,
    /// The slide the caret is on (0-based).
    pub slide: usize,
    /// The slide to put the caret on when the editor next reloads.
    pub reload_slide: Option<usize>,
    /// The selection to restore, in that section, when the editor next reloads.
    pub reload_caret: Option<(SectionId, Range<usize>)>,
    /// Focus handle of **Suggest breaks**.
    pub suggest_focus: FocusHandle,
    /// The running Suggest breaks proposal; dropping it cancels it.
    pub suggesting: Option<Task<()>>,
    /// Keeps the editor's event and caret subscriptions alive.
    pub subscriptions: Vec<Subscription>,
    /// The parish Theme generation the frames and fits below belong to.
    pub theme_generation: u64,
    /// Composed slide frames, by (section name, slide body).
    pub frames: FrameCache<super::navigator::FrameKey>,
    /// Slides whose composition failed. Kept apart from the cache so a failure
    /// is not forgotten when its entry is evicted.
    pub failed: HashSet<super::navigator::FrameKey>,
    /// Compositions in flight; dropping one cancels it.
    pub pending: HashMap<super::navigator::FrameKey, Task<()>>,
    /// Whether each slide of every section fits, by the same key as its frame.
    pub fits: HashMap<super::navigator::FrameKey, super::fit::FitCheck>,
    /// The rename field of the selected section.
    pub rename: Option<super::section_actions::Rename>,
    /// A section whose row takes focus after a move.
    pub focus_row: Option<SectionId>,
    /// The sections list's bounded scroll.
    pub list_scroll: Scroll,
    /// The selected row, as (place, section), the list last scrolled to.
    pub shown_selected: Option<(usize, SectionId)>,
    /// The focused row the list last scrolled to.
    pub shown_focused: Option<(usize, SectionId)>,
    /// One focus handle per slide thumbnail of the selected section.
    pub thumbs: Vec<FocusHandle>,
    /// The focused thumbnail the body last scrolled to.
    pub shown_thumb: Option<usize>,
    /// The thumbnail this render scrolls into view once it is painted.
    pub reveal_thumb: Option<usize>,
    /// Where in the lyric editor the caret was last scrolled to.
    pub shown_caret: Rc<RefCell<Option<CaretAt>>>,
    /// The message of the last toast this visit posted, so the next edit can
    /// take it back (its Undo would undo the newer edit instead).
    pub last_toast: Option<gpui::SharedString>,
}

impl LyricsView {
    /// A fresh view for one visit.
    pub fn new(cx: &mut App) -> Self {
        Self {
            overlays: None,
            selected: None,
            add: None,
            add_first: cx.focus_handle(),
            focus_add_first: false,
            rows: HashMap::new(),
            head_anchor: Anchor::default(),
            empty_anchor: Anchor::default(),
            reload: false,
            focus_area: false,
            area: None,
            shown: None,
            slide: 0,
            reload_slide: None,
            reload_caret: None,
            suggest_focus: cx.focus_handle().tab_stop(true),
            suggesting: None,
            subscriptions: Vec::new(),
            theme_generation: 0,
            frames: FrameCache::new(EDITOR_FRAME_CAPACITY),
            failed: HashSet::new(),
            pending: HashMap::new(),
            fits: HashMap::new(),
            rename: None,
            focus_row: None,
            list_scroll: Scroll::new(),
            shown_selected: None,
            shown_focused: None,
            thumbs: Vec::new(),
            shown_thumb: None,
            reveal_thumb: None,
            shown_caret: Rc::default(),
            last_toast: None,
        }
    }

    /// The session replaced the working content.
    pub fn content_replaced(&mut self) {
        self.reload = true;
        // Its offsets were for the text that was just replaced.
        self.reload_caret = None;
    }

    /// Keeps the selection on an existing section: the selected one, else the
    /// first. Returns the section's position.
    pub fn resolve_selection(&mut self, content: &ArrangementLyrics) -> Option<usize> {
        let found = self
            .selected
            .and_then(|id| content.sections.iter().position(|section| section.id == id));
        let at = found.or((!content.sections.is_empty()).then_some(0));
        self.selected = at.map(|at| content.sections[at].id);
        at
    }
}
