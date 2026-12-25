//! The Masses destination's screens that read the parish database.

pub(crate) mod index;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the screens ask for readiness from T3.13b2")
)]
pub(crate) mod readiness;
mod shared;
pub(crate) mod templates;
