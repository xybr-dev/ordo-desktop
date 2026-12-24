use crate::identity::{EntityId, RevisionId, Timestamp};

mod general_presentation;
mod response_entry;

fn entity(n: u8) -> EntityId {
    EntityId::from_random_bytes([n; 16])
}

fn revision(n: u8) -> RevisionId {
    RevisionId::from_entity(entity(n))
}

fn noon() -> Timestamp {
    Timestamp::from_millis(43_200_000)
}
