//! The editor's text fields. One typing session is one step of Undo, and a
//! text that is refused leaves what was stored before the session.

use domain::{identity::MassItemId, mass_planning::TemplateDetails};
use gpui::{Context, SharedString, Subscription, Window};
use storage::MassTemplateContent;
use ui::primitives::field::{FieldEvent, FieldState};

use super::{TemplateEditor, retitle};
use crate::masses::{editing::StructureEditor as _, templates::naming::refused_name};

/// Which text of the template a field edits.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum Text {
    Name,
    Purpose,
    ResponseHeader,
    PsalmHeader,
    Title(MassItemId),
}

/// An optional text of the details. Blank is no text.
fn optional(details: &mut TemplateDetails, which: Text) -> Option<&mut Option<String>> {
    match which {
        Text::Purpose => Some(&mut details.purpose),
        Text::ResponseHeader => Some(&mut details.response_header),
        Text::PsalmHeader => Some(&mut details.psalm_header),
        Text::Name | Text::Title(_) => None,
    }
}

impl Text {
    fn read(self, content: &MassTemplateContent) -> String {
        let details = &content.details;
        let text = match self {
            Self::Name => return content.name.clone(),
            Self::Title(id) => {
                let item = content.sections.item(id);
                return item.map_or_else(String::new, |item| item.title().to_owned());
            }
            Self::Purpose => &details.purpose,
            Self::ResponseHeader => &details.response_header,
            Self::PsalmHeader => &details.psalm_header,
        };
        text.clone().unwrap_or_default()
    }

    fn write(self, content: &mut MassTemplateContent, typed: &str) {
        match self {
            Self::Name => content.name = typed.trim().to_owned(),
            Self::Title(id) => {
                let item = content.sections.item(id);
                if let Some(Ok(item)) = item.map(|item| retitle(item, typed)) {
                    // The item was just read from these sections.
                    let _ = content.sections.replace_item(item);
                }
            }
            which => {
                if let Some(text) = optional(&mut content.details, which) {
                    *text = Some(typed.to_owned()).filter(|typed| !typed.trim().is_empty());
                }
            }
        }
    }
}

pub(super) struct Binding {
    field: FieldState,
    /// The stored text the field last showed or wrote; `None` loads it again.
    shown: Option<String>,
    /// What was stored when this typing session began.
    before: Option<String>,
    /// Why what is typed now can't be stored.
    reason: Option<SharedString>,
    _events: Subscription,
}

impl TemplateEditor {
    /// The field for `which`, showing the stored text, and why what is in it
    /// is refused.
    pub(super) fn text_field(
        &mut self,
        which: Text,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (FieldState, Option<SharedString>) {
        let now = which.read(self.draft.session.read(cx).content());
        let binding = self.texts.entry(which).or_insert_with(|| {
            let field = FieldState::new(window, cx);
            let weak = cx.weak_entity();
            let events = field.subscribe(cx, move |event, cx| {
                let _ = weak.update(cx, |editor, cx| match event {
                    FieldEvent::Changed => editor.typed(which, cx),
                    FieldEvent::FocusLeft => editor.text_left(which, cx),
                });
            });
            Binding {
                field,
                shown: None,
                before: None,
                reason: None,
                _events: events,
            }
        });
        // Undo, the outline's rename and a refused text all land here.
        if binding.shown.as_deref() != Some(now.as_str()) {
            binding.field.set_value(now.clone(), window, cx);
            binding.shown = Some(now);
            binding.before = None;
            binding.reason = None;
        }
        (binding.field.clone(), binding.reason.clone())
    }

    fn typed(&mut self, which: Text, cx: &mut Context<Self>) {
        let Some(binding) = self.texts.get(&which) else {
            return;
        };
        let typed = binding.field.value(cx);
        let before = binding.before.clone().or_else(|| binding.shown.clone());
        let reason = self.refusal(which, &typed, cx);
        let keep = match (&reason, &before) {
            (Some(_), Some(before)) => before.clone(),
            _ => typed.to_string(),
        };
        self.draft.session.update(cx, |session, cx| {
            session.text_edited(|content| which.write(content, &keep), cx);
        });
        let stored = which.read(self.draft.session.read(cx).content());
        if let Some(binding) = self.texts.get_mut(&which) {
            binding.shown = Some(stored);
            binding.before = before;
            binding.reason = reason;
        }
        cx.notify();
    }

    fn text_left(&mut self, which: Text, cx: &mut Context<Self>) {
        self.flush(cx);
        if let Some(binding) = self.texts.get_mut(&which) {
            binding.before = None;
            if binding.reason.take().is_some() {
                binding.shown = None;
            }
        }
        cx.notify();
    }

    /// A template's name follows the list's rule, and an item needs one.
    fn refusal(&self, which: Text, typed: &str, cx: &Context<Self>) -> Option<SharedString> {
        match which {
            Text::Name => {
                let store = self.store.upgrade()?;
                refused_name(store.read(cx).templates(), typed, Some(self.id))
            }
            Text::Title(id) => {
                let content = self.draft.session.read(cx).content();
                let item = content.sections.item(id)?;
                retitle(item, typed).err()
            }
            Text::Purpose | Text::ResponseHeader | Text::PsalmHeader => None,
        }
    }
}
