//! `.ordo` inspection, and decoding of song-import v2 (T2.10) and
//! liturgy-import v2 (T3.14).
//!
//! A read takes a file's bytes to a typed
//! [`domain::song_library::import::ImportDocument`] or
//! [`domain::mass_planning::liturgy_import::LiturgyDocument`], or to a list of
//! findings. It reads the archive into memory, never extracts to disk, and
//! takes no handle on any Parish: reading cannot change anything.
//!
//! The container rules are ported from the T0.8 spike (entry-name rules,
//! duplicate and unlisted entries, links, size and ratio ceilings, manifest
//! strictness, payload size and hash) with the kind set narrowed to
//! those two; the production code does not depend on the spike.

mod container;
mod findings;
mod liturgy_import;
mod payload;
mod song_import;
mod strict_json;

pub use container::InspectLimits;
#[cfg(feature = "fault-injection")]
pub use container::{ManifestOverrides, RawEntry, pack_for_tests, pack_raw_for_tests};
pub use findings::{Finding, FindingCode};
pub use liturgy_import::{LiturgyImportRead, read_liturgy_import, read_liturgy_import_bytes};
pub use song_import::{
    SongImportRead, encode_song_import, read_song_import, read_song_import_bytes,
};
