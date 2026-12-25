//! The sample slide beside the controls, drawn off the GPUI thread.
//!
//! One drawing is in flight at a time. A request made meanwhile takes the place
//! of any still waiting, so only the latest is drawn next.

use std::{rc::Rc, sync::Arc};

use domain::themes::ThemeFinding;
use gpui::{AppContext as _, Context, Task};
use rendering::{Frame, ResolvedTheme, TargetDensity, TemplateContent, render_template};
use storage::ThemeRecord;

use crate::{
    plate_images,
    themes::{library::store::ThemeLibrarySource, runtime::resolve_record},
};

/// One slide to draw.
pub(super) struct Request {
    /// The Theme as staged; `None` is Ordo Black.
    pub(super) record: Option<ThemeRecord>,
    pub(super) content: TemplateContent,
}

pub(super) struct Preview {
    source: Rc<dyn ThemeLibrarySource>,
    next: Option<Request>,
    /// Dropping it, with the editor, cancels the drawing.
    drawing: Option<Task<()>>,
    /// The Theme of the slide shown. Holding it keeps its background plate, so
    /// the next drawing reuses the same image.
    theme: Arc<ResolvedTheme>,
    frame: Option<Arc<Frame>>,
    overflows: bool,
}

impl Preview {
    pub(super) fn new(source: Rc<dyn ThemeLibrarySource>) -> Self {
        Self {
            source,
            next: None,
            drawing: None,
            theme: Arc::default(),
            frame: None,
            overflows: false,
        }
    }

    /// The last slide drawn; `None` before the first.
    pub(super) fn frame(&self) -> Option<Arc<Frame>> {
        self.frame.clone()
    }

    /// Whether the slide shown has text that does not fit it.
    pub(super) fn overflows(&self) -> bool {
        self.overflows
    }

    pub(super) fn show(&mut self, request: Request, cx: &mut Context<Self>) {
        self.next = Some(request);
        if self.drawing.is_none() {
            self.draw(cx);
        }
    }

    fn draw(&mut self, cx: &mut Context<Self>) {
        let Some(Request { record, content }) = self.next.take() else {
            return;
        };
        let source = self.source.clone();
        self.drawing = Some(cx.spawn(async move |this, cx| {
            let (theme, image) = match record {
                Some(record) => {
                    let loaded = resolve_record(source.as_ref(), record, cx).await;
                    (loaded.theme, loaded.image)
                }
                None => (Arc::default(), None),
            };
            let drawn_with = theme.clone();
            let drawn = cx
                .background_spawn(async move {
                    render_template(&content, &drawn_with, TargetDensity::SCALE_100)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.drawing = None;
                if let (Some(plate), Some(image)) = (theme.plate(), image) {
                    plate_images::adopt(plate, image, cx);
                }
                this.theme = theme;
                match drawn {
                    Ok((frame, diagnostics)) => {
                        this.overflows = diagnostics
                            .findings
                            .iter()
                            .any(|finding| matches!(finding, ThemeFinding::Overflow { .. }));
                        this.frame = Some(Arc::new(frame));
                    }
                    Err(error) => {
                        eprintln!("a Theme sample could not be drawn: {error}");
                        this.overflows = true;
                        this.frame = None;
                    }
                }
                cx.defer(plate_images::release_dead);
                this.draw(cx);
                cx.notify();
            });
        }));
    }
}
