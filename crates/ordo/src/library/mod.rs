//! The Library's reusable entries beside Songs: Responses & Prayers and General
//! Presentations, over one shared browser.

use storage::{Storage, StorageError};

use crate::{
    performance::hot_path::{self, HotPathKind},
    songs::StorageSlot,
    themes::runtime::StoreFuture,
};

pub(crate) mod binding;
pub(crate) mod browser;
pub(crate) mod general_presentations;
pub(crate) mod responses_prayers;
pub(crate) mod reveal;
pub(crate) mod rows;
pub(crate) mod saving;
pub(crate) mod slides;
pub(crate) mod words;

/// Asks the open database, or answers that there is none.
fn ask<T: 'static, F>(slot: &StorageSlot, ask: impl FnOnce(&Storage) -> F) -> StoreFuture<T>
where
    F: Future<Output = Result<T, StorageError>> + 'static,
{
    hot_path::note(HotPathKind::WorkerSend);
    match slot.with(ask) {
        Some(answer) => Box::pin(answer),
        None => Box::pin(async { Err(StorageError::WorkerUnavailable) }),
    }
}
