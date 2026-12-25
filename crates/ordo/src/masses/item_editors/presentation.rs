//! The editor of a General Presentation item: where its Slides come from, the
//! Slides drawn in the Mass's Theme, and the delivery context that only the
//! operator sees. The context belongs to the item, whatever its Slides follow.
//!
//! A Mass stores no picture of its own, so a picture is chosen in the Library.

use std::{cell::RefCell, collections::HashSet, rc::Rc, sync::Arc};

use domain::{
    identity::{ManagedAssetId, MassItemId, PresentationSlideId, ThemeId},
    mass_planning::{LocalContent, PlanItem},
    pagination::SlideKind,
    private_text::PrivateText,
    reusable_content::{PresentationContent, PresentationSlide, SlideContent},
    themes::{DegradedCause, ordo_black},
};
use gpui::{
    AnyElement, App, AppContext as _, AsyncApp, Context, Div, ParentElement, SharedString,
    Stateful, Styled, Task, Window, div, prelude::*, px, rgb,
};
use rendering::ResolvedTheme;
use storage::{MassPlanContent, NamedContent};
use ui::{
    primitives::{Availability, button::Button},
    tokens,
};

use super::{
    Planner, Slot, absent, shown,
    source::{Source, put},
};
use crate::{
    library::{
        binding::TextSlot as _,
        general_presentations::{
            editor::Slot as SlideText,
            pictures::{Look as PictureLook, Shown, decoded, watch},
            seconds, text_slide,
        },
        rows::{Row, step_within},
        slides::{SLIDE_WIDTH, SlideKey, Slides, presentation_keys},
    },
    masses::{
        editing::{RETRY_BEFORE_CHOICE, StructureEditor as _},
        index::store::MassesSource,
    },
    plate_images,
    themes::{parish_theme, runtime::resolve_record},
    three_panes::{Look, PaneOwner as _},
};

const MISSING: &str = "Its picture is missing from storage. A new picture is added in the Library.";
const DAMAGED: &str = "Its picture is damaged. A new picture is added in the Library.";
const UNREAD: &str = "Its picture couldn\u{2019}t be read.";

/// `content` as the Library's editor reads and writes its texts.
pub(super) fn named(content: PresentationContent) -> NamedContent<PresentationContent> {
    NamedContent {
        name: String::new(),
        content,
    }
}

/// Whether the congregation is shown anything of `slide`.
fn projects(slide: &PresentationSlide) -> bool {
    match &slide.content {
        SlideContent::Text { body, .. } => !body.trim().is_empty(),
        SlideContent::Image { image, .. } => image.is_some(),
    }
}

fn picture_of(slide: &PresentationSlide) -> Option<ManagedAssetId> {
    match slide.content {
        SlideContent::Image { image, .. } => image,
        SlideContent::Text { .. } => None,
    }
}

/// A Theme of the Mass or the item that is not the parish's default.
struct OwnTheme {
    id: ThemeId,
    /// `None` while being read; the flag says Ordo Black stands in for it.
    read: Option<(Arc<ResolvedTheme>, bool)>,
    _reading: Task<()>,
}

/// The Theme the item's Slides are drawn in.
enum Drawn {
    Parish,
    Own(Arc<ResolvedTheme>, bool),
    Reading,
}

/// What the Slides of the selected item are drawn with.
#[derive(Default)]
pub(super) struct Drawing {
    theme: Option<OwnTheme>,
    shown: Shown,
    /// The image Slides last painted inside the pane.
    on_screen: Rc<RefCell<HashSet<PresentationSlideId>>>,
}

impl Drawing {
    pub(super) fn release(&mut self, cx: &mut App) {
        self.shown.release(cx);
    }
}

async fn read_picture(
    source: Rc<dyn MassesSource>,
    asset: ManagedAssetId,
    cx: AsyncApp,
) -> PictureLook {
    match source.picture(asset).await {
        Ok(Ok(bytes)) => {
            cx.background_spawn(async move { decoded(&bytes, DAMAGED) })
                .await
        }
        Ok(Err(DegradedCause::Missing)) => PictureLook::Unavailable(MISSING),
        Ok(Err(DegradedCause::Corrupt)) => PictureLook::Unavailable(DAMAGED),
        Err(error) => {
            eprintln!("a Slide's picture could not be read: {error}");
            PictureLook::Unavailable(UNREAD)
        }
    }
}

impl Planner {
    pub(super) fn presentation_editor(
        &mut self,
        id: MassItemId,
        item: &PlanItem,
        context: Option<&PrivateText>,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (source, content) = self.source_part(id, item, look, cx);
        let content = match content {
            Some(LocalContent::Presentation(content)) => Some(content),
            _ => None,
        };
        let held = Source::of(item).unwrap_or_default();
        let own = held.content.is_some();
        let said = absent(item).or(match &content {
            Some(shown) if !shown.slides.iter().any(projects) => {
                Some("There is no Slide for the congregation to see yet.")
            }
            Some(_) => Some(
                "The congregation sees the Slides, never the delivery context or a picture\u{2019}s \
                 description.",
            ),
            None => (held.entry.is_none() && !own)
                .then_some("Nothing is chosen, so the congregation has nothing to see."),
        });
        let part = look.stack().child(source).children(said.map(|said| {
            look.meta(said)
                .debug_selector(move || format!("item-shows-{said}"))
        }));
        let slides =
            content.map(|content| self.slides_part(id, item, &content, own, look, window, cx));
        let context = self.context_part(id, context, look, window, cx);
        look.column().child(part).children(slides).child(context)
    }

    #[allow(clippy::too_many_arguments, reason = "one list's content and frame")]
    fn slides_part(
        &mut self,
        id: MassItemId,
        item: &PlanItem,
        content: &PresentationContent,
        own: bool,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let editable = own && self.editable();
        let theme = self.drawn_theme(item, cx);
        let shown = &self.editors.drawing.shown;
        let keys = presentation_keys(&content.slides, |asset| shown.size(asset));
        let wanted: HashSet<SlideKey> = keys.iter().flatten().cloned().collect();
        let slides: fn(&mut Self) -> &mut Slides = |planner| &mut planner.editors.slides;
        let mut stands_in = false;
        match theme {
            Drawn::Parish => {
                let held = &mut self.editors.slides;
                held.request(SlideKind::GeneralText, &wanted, slides, cx);
            }
            Drawn::Own(theme, unread) => {
                stands_in = unread;
                let held = &mut self.editors.slides;
                held.request_in(SlideKind::GeneralText, &wanted, theme, slides, cx);
            }
            Drawn::Reading => {}
        }
        self.request_pictures(&content.slides, cx);
        let note = stands_in.then(|| {
            look.meta("The chosen Theme can\u{2019}t be read, so the Slides are in Ordo Black.")
                .debug_selector(|| "presentation-theme-unread".into())
                .text_color(rgb(look.palette.warning))
        });
        let time = content.auto_play_seconds;
        let timed = format!(
            "Each Slide stays {} when auto-play runs, unless it has its own time.",
            seconds(time)
        );
        let count = content.slides.len();
        let mut part = look
            .stack()
            .child(look.strong("Slides"))
            .child(look.meta(timed))
            .children(note);
        for (at, (slide, keys)) in content.slides.iter().zip(&keys).enumerate() {
            let place = (at + 1, count);
            let card = self.slide_card(id, place, slide, time, keys, editable, look, window, cx);
            part = part.child(card);
        }
        if count == 0 {
            part = part.child(look.meta("No Slides yet."));
        }
        if editable {
            let planner = cx.weak_entity();
            let add = Button::new("presentation-add-slide", "Add text Slide", look.environment)
                .on_surface(look.surface())
                .on_activate(move |_, cx| {
                    let _ = planner.update(cx, |planner, cx| planner.add_slide(id, cx));
                });
            let add = self.part("presentation-add-slide", look, div().flex().child(add), cx);
            part = part
                .child(add)
                .child(look.meta("A new picture is added in the Library."));
        } else if !own && self.editable() {
            part = part.child(look.meta("Customize for this Mass to change the Slides here."));
        }
        part
    }

    #[allow(clippy::too_many_arguments, reason = "one Slide's place and frame")]
    fn slide_card(
        &mut self,
        id: MassItemId,
        (number, count): (usize, usize),
        slide: &PresentationSlide,
        entry_time: u32,
        keys: &[SlideKey],
        editable: bool,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let slide_id = slide.id;
        let pictured = matches!(slide.content, SlideContent::Image { .. });
        let kind = if pictured { "Image" } else { "Text" };
        let asset = picture_of(slide);
        let mut words = look.stack().flex_1().min_w(px(SLIDE_WIDTH));
        if editable {
            let row = Row {
                key: slide_id.entity().to_string().into(),
                named: format!("Slide {number}"),
                number,
                count,
            };
            words = words.child(self.row_buttons(
                &row,
                Availability::Available,
                look,
                move |planner: &mut Self, up, window, cx| {
                    planner.move_slide(id, slide_id, up, window, cx);
                },
                move |planner: &mut Self, window, cx| {
                    planner.remove_slide(id, slide_id, window, cx);
                },
                cx,
            ));
        }
        if pictured && asset.is_none() {
            words = words.child(
                look.meta("No picture yet. A new picture is added in the Library.")
                    .debug_selector(move || format!("slide-{number}-no-picture"))
                    .text_color(rgb(look.palette.warning)),
            );
        }
        let header = (SlideText::Header(slide_id), "header", "header (optional)");
        let texts = if pictured {
            [
                header,
                (
                    SlideText::Caption(slide_id),
                    "caption",
                    "caption (optional)",
                ),
                (
                    SlideText::Description(slide_id),
                    "description",
                    "description (never projected)",
                ),
            ]
        } else {
            [
                header,
                (SlideText::Body(slide_id), "text", "text"),
                (SlideText::Footer(slide_id), "footer", "footer (optional)"),
            ]
        };
        let alone = named(PresentationContent {
            slides: vec![slide.clone()],
            ..PresentationContent::default()
        });
        for (text, part, what) in texts {
            let stored = text.read(&alone);
            let label = format!("Slide {number} {what}");
            words = words.child(if editable {
                let key = SharedString::from(format!("slide-{part}-{number}"));
                let slot = Slot::Slide(id, text);
                self.input(slot, stored, key, label, look, window, cx)
            } else {
                shown(label, stored, look).into_any_element()
            });
        }
        if editable {
            let text = SlideText::SlideTime(slide_id);
            let slot = Slot::Slide(id, text);
            let key = SharedString::from(format!("slide-time-{number}"));
            let label = format!("Slide {number} auto-play seconds (optional)");
            let stored = text.read(&alone);
            words = words.child(self.input(slot, stored, key, label, look, window, cx));
            let refused = self.editors.refused.as_ref().filter(|(of, _)| *of == slot);
            words = words.children(refused.map(|(_, why)| {
                look.meta(why.clone())
                    .debug_selector(move || format!("slide-time-{number}-refused"))
                    .text_color(rgb(look.palette.warning))
            }));
        }
        let applies = match slide.auto_play_seconds {
            Some(own) => format!("Has its own time, {}.", seconds(own)),
            None => format!("Takes the default time, {}.", seconds(entry_time)),
        };
        words = words.child(
            look.meta(applies)
                .debug_selector(move || format!("slide-{number}-applies")),
        );
        let drawing = &self.editors.drawing;
        let inside = drawing.on_screen.borrow().contains(&slide_id);
        let boxed = asset.map(|asset| {
            let environment = look.environment;
            drawing
                .shown
                .picture_box(inside, asset, number, environment)
        });
        let watched = asset.map(|_| watch(&drawing.on_screen, slide_id, cx));
        let empty = if pictured {
            "No picture to show."
        } else {
            "No words yet."
        };
        let screens = self.editors.slides.pictures(
            number,
            keys,
            empty,
            |screen| format!("Screen {screen} of Slide {number}"),
            boxed,
            look.environment,
        );
        let body = div()
            .flex()
            .flex_wrap()
            .items_start()
            .relative()
            .w_full()
            .gap(look.size(tokens::spacing::GROUP))
            .child(words)
            .child(screens)
            .children(watched);
        let name = format!("Slide {number} \u{b7} {kind}");
        self.row_frame(format!("slide-{number}"), name, look)
            .child(body)
            .into_any_element()
    }

    /// The private delivery context, set apart from what is projected.
    fn context_part(
        &mut self,
        id: MassItemId,
        context: Option<&PrivateText>,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let label = "Delivery context (operator only)";
        let stored = context.map_or_else(String::new, |said| said.for_operator().to_owned());
        let field = if self.editable() {
            let slot = Slot::Context(id);
            let key = "presentation-context".into();
            self.input(slot, stored, key, label.to_owned(), look, window, cx)
        } else {
            shown(label, stored, look).into_any_element()
        };
        let name = "Private delivery context".to_owned();
        self.row_frame("presentation-private".to_owned(), name, look)
            .border_dashed()
            .child(look.meta("For this Mass only, and never projected."))
            .child(field)
    }

    fn drawn_theme(&mut self, item: &PlanItem, cx: &mut Context<Self>) -> Drawn {
        let content = self.draft().session.read(cx).content();
        let chosen = item.theme().or(content.details.theme);
        let Some(id) = chosen.filter(|id| parish_theme(cx).id() != Some(*id)) else {
            return Drawn::Parish;
        };
        let held = self.editors.drawing.theme.as_ref();
        if held.is_none_or(|held| held.id != id) {
            let reading = self.read_theme(id, cx);
            self.editors.drawing.theme = Some(reading);
        }
        let held = self.editors.drawing.theme.as_ref();
        match held.and_then(|held| held.read.as_ref()) {
            Some((theme, stands_in)) => Drawn::Own(theme.clone(), *stands_in),
            None => Drawn::Reading,
        }
    }

    fn read_theme(&self, id: ThemeId, cx: &mut Context<Self>) -> OwnTheme {
        // Ordo Black is built in and never stored.
        if id == ordo_black().id() {
            return OwnTheme {
                id,
                read: Some((Arc::default(), false)),
                _reading: Task::ready(()),
            };
        }
        let source = self.store().read(cx).source();
        let asked = source.theme(id);
        let reading = cx.spawn(async move |planner, cx| {
            let loaded = match asked.await {
                Ok(record) => Some(resolve_record(source.as_ref(), record, cx).await),
                Err(error) => {
                    eprintln!("a Mass's Theme could not be read: {error}");
                    None
                }
            };
            let _ = planner.update(cx, |planner, cx| {
                let read = match loaded {
                    Some(loaded) => {
                        if let (Some(plate), Some(image)) = (loaded.theme.plate(), loaded.image) {
                            plate_images::adopt(plate, image, cx);
                        }
                        (loaded.theme, false)
                    }
                    None => (Arc::default(), true),
                };
                let held = planner.editors.drawing.theme.as_mut();
                if let Some(held) = held.filter(|held| held.id == id) {
                    held.read = Some(read);
                    cx.notify();
                }
            });
        });
        OwnTheme {
            id,
            read: None,
            _reading: reading,
        }
    }

    /// Decodes the pictures of the image Slides on screen, a few at most.
    fn request_pictures(&mut self, slides: &[PresentationSlide], cx: &mut Context<Self>) {
        let on_screen = self.editors.drawing.on_screen.borrow().clone();
        let pictured: Vec<ManagedAssetId> = slides
            .iter()
            .filter(|slide| on_screen.contains(&slide.id))
            .filter_map(picture_of)
            .collect();
        let source = self.store().read(cx).source();
        self.editors.drawing.shown.request(
            &pictured,
            move |asset, cx| read_picture(source, asset, cx),
            |planner: &mut Self| &mut planner.editors.drawing.shown,
            cx,
        );
        let held: HashSet<PresentationSlideId> = slides.iter().map(|slide| slide.id).collect();
        let mut on_screen = self.editors.drawing.on_screen.borrow_mut();
        on_screen.retain(|id| held.contains(id));
    }

    /// The Slides the item holds itself, and whether they are for this Mass
    /// only rather than a copy.
    fn own_slides(&self, id: MassItemId, cx: &App) -> Option<(PresentationContent, bool)> {
        let content = self.draft().session.read(cx).content();
        let source = Source::of(content.sections.item(id)?)?;
        match source.held()? {
            (LocalContent::Presentation(held), own) => Some((held.clone(), own)),
            (LocalContent::Response(_), _) => None,
        }
    }

    /// Stores what was typed into one text of a Slide, or says why it isn't a
    /// time.
    pub(super) fn slide_typed(
        &mut self,
        id: MassItemId,
        text: SlideText,
        typed: &str,
        cx: &mut Context<Self>,
    ) -> Option<SharedString> {
        if let Some(reason) = text.refusal(typed) {
            return Some(reason.into());
        }
        let (held, own) = self.own_slides(id, cx)?;
        let mut held = named(held);
        text.write(&mut held, typed);
        self.type_in(put(id, own, LocalContent::Presentation(held.content)), cx);
        None
    }

    pub(super) fn context_typed(&mut self, id: MassItemId, typed: &str, cx: &mut Context<Self>) {
        let context = (!typed.trim().is_empty()).then(|| PrivateText::from(typed));
        self.type_in(
            move |plans, plan, next| plans.set_delivery_context(plan, next, id, context),
            cx,
        );
    }

    /// The working copy after `apply` to the item's Slides, when that changes
    /// anything.
    fn changed_slides(
        &mut self,
        id: MassItemId,
        apply: impl FnOnce(&mut Vec<PresentationSlide>),
        cx: &mut Context<Self>,
    ) -> Option<MassPlanContent> {
        let (mut held, own) = self.own_slides(id, cx)?;
        apply(&mut held.slides);
        self.after(put(id, own, LocalContent::Presentation(held)), cx)
    }

    fn add_slide(&mut self, id: MassItemId, cx: &mut Context<Self>) {
        let slide = text_slide();
        let slide_id = slide.id;
        let Some(next) = self.changed_slides(id, |slides| slides.push(slide), cx) else {
            return;
        };
        if self.commit(next, RETRY_BEFORE_CHOICE, cx) {
            self.editors.focus_next = Some(Slot::Slide(id, SlideText::Body(slide_id)));
            cx.notify();
        }
    }

    fn move_slide(
        &mut self,
        id: MassItemId,
        slide: PresentationSlideId,
        up: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((held, _)) = self.own_slides(id, cx) else {
            return;
        };
        let Some(at) = held.slides.iter().position(|held| held.id == slide) else {
            return;
        };
        let home = self.panes().middle_focus().clone();
        let Some(to) = step_within(at, up, held.slides.len(), &home, window, cx) else {
            return;
        };
        if let Some(next) = self.changed_slides(id, |slides| slides.swap(at, to), cx) {
            self.commit(next, RETRY_BEFORE_CHOICE, cx);
        }
    }

    /// Removes a Slide; its toast has **Undo**.
    fn remove_slide(
        &mut self,
        id: MassItemId,
        slide: PresentationSlideId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((held, _)) = self.own_slides(id, cx) else {
            return;
        };
        let Some(at) = held.slides.iter().position(|held| held.id == slide) else {
            return;
        };
        // Its button goes with it.
        window.focus(&self.panes().middle_focus().clone(), cx);
        let remove = |slides: &mut Vec<PresentationSlide>| {
            slides.remove(at);
        };
        let Some(next) = self.changed_slides(id, remove, cx) else {
            return;
        };
        let done = format!("Removed Slide {}.", at + 1);
        self.commit_undoably(next, done.into(), None, RETRY_BEFORE_CHOICE, cx);
    }
}
