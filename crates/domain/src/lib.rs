//! Pure Ordo domain types and rules.
//!
//! Domain Modules enter through milestone tasks and stay free of GPUI,
//! persistence, filesystem, network, and operating-system window types.
//!
//! T1.1 adds [`presentation`]: an immutable Presentation snapshot whose
//! constructors reject duplicate identities, unresolved Themes, and auto-play
//! outside General Presentations before the Presenter can see it.
//!
//! T2.1 adds [`identity`]: canonical UUIDv4 entity handles, the typed ids the
//! parish store uses, and the canonical UTC timestamp codec.
//!
//! T2.2 adds [`revisions`]: pure edit-safety mechanics (text coalescing, the
//! editor Undo stack, History sessions and grouping) with time passed in.
//!
//! T2.3 adds [`song_library`]: Song works, Arrangements, Choirs, and their
//! repertoire, pagination, and authored-content invariants.
//!
//! T2.7 adds [`pagination`]: the manual slide boundary that a blank lyric line
//! creates, and the Split and Join edits over it.
//!
//! T3.2 adds [`themes`]: the Theme model, protected Ordo Black, and structured
//! Theme findings.
//!
//! T3.4 adds [`mass_sections`], the ordered sections of a Mass structure, and
//! [`mass_planning`]: Mass templates, their conditional rules, copying and
//! ranking.
//!
//! T3.6 adds [`civil`], local dates and times, and Celebrations and Mass plans
//! to [`mass_planning`].
//!
//! T3.15 adds [`reusable_content`]: Responses & Prayers and General
//! Presentations, and [`projected_header`], which they share with Mass items.
//!
//! T3.9 adds [`private_text`], the words only the operator reads.

pub mod civil;
pub mod identity;
pub mod mass_planning;
pub mod mass_sections;
pub mod pagination;
pub mod presentation;
pub mod private_text;
pub mod projected_header;
pub mod reusable_content;
pub mod revisions;
pub mod song_library;
pub mod themes;
