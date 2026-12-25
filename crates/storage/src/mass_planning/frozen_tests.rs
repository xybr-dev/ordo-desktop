//! The stored form a plan had when it was frozen. A parish's plans are kept in
//! this form, so it must keep loading whatever fields are added.

use domain::identity::{CelebrationId, MassPlanId, RevisionId};
use domain::song_library::ArchiveState;

use super::plan_content::{checked, decode, stand_in};

/// A plan using every field and every kind of item, byte for byte as stored by
/// `schema_version` 1. Never edit it.
const FULL_PLAN: &str = concat!(
    r#"{"schema_version":1,"schedule":{"date":"2026-12-24","time":"18:00","anticipated":true},"#,
    r#""language":"Tagalog","details":{"choir":"00000000-0000-4000-8000-000000000901","presider":"Fr. Jose","#,
    r#""location":"Chapel","notes":"Bring candles","theme":"00000000-0000-4000-8000-000000000902","#,
    r#""response_header":"R.","psalm_header":"Salmo"},"#,
    r#""template":{"source":"00000000-0000-4000-8000-000000000730","#,
    r#""revision":"00000000-0000-4000-8000-000000000731"},"#,
    r##""title_cue":{"enabled":false,"title":"Pasko","appearance":{"background":{"image":{"##,
    r##""asset":"00000000-0000-4000-8000-000000000905","focal":{"x":30,"y":70},"overlay":null,"fallback":"#010203"}}}},"##,
    r#""bindings":[{"entry":{"response":"00000000-0000-4000-8000-000000000701"},"#,
    r#""revision":"00000000-0000-4000-8000-000000000703"},"#,
    r#"{"entry":{"presentation":"00000000-0000-4000-8000-000000000702"},"#,
    r#""revision":"00000000-0000-4000-8000-000000000704"}],"#,
    r#""sections":[{"id":"00000000-0000-4000-8000-000000000001","label":"Word","items":["#,
    r#"{"id":"00000000-0000-4000-8000-000000000101","title":"Entrance","own_title":false,"#,
    r#""requirement":"required","#,
    r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
    r#""theme":"00000000-0000-4000-8000-000000000903","needs_review":false,"#,
    r#""content":{"song":{"moment":"Entrance","arrangement":"00000000-0000-4000-8000-000000000904","#,
    r#""identification":{"shown":true,"title":null,"credits":null},"local":null}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000102","title":"Psalm","own_title":false,"#,
    r#""requirement":{"conditional":{"mode":"include_only_on","days":["sunday"],"seasons":[]}},"#,
    r#""inclusion":{"outcome":"included","#,
    r#""reason":{"matched":{"day":"sunday","season":null}},"operator":"omit"},"#,
    r#""theme":null,"needs_review":true,"#,
    r#""content":{"psalm":{"header":{"own":"Tugon"},"reference":"Ps 98","refrain":"Sing","#,
    r#""verses":[],"projected":false}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000103","title":"Second Reading","own_title":false,"#,
    r#""requirement":{"conditional":{"mode":"include_only_on","days":["sunday"],"seasons":[]}},"#,
    r#""inclusion":{"outcome":"unresolved","#,
    r#""reason":{"missing":{"day":true,"season":false}},"operator":"include"},"#,
    r#""theme":null,"needs_review":false,"#,
    r#""content":{"reading":{"role":"second_reading","own_exchanges":false,"#,
    r#""title":null,"reference":"Heb 1","text":null,"#,
    r#""projected":false,"acclamation":null,"opening":[],"closing":[]}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000104","title":"Sequence","own_title":false,"#,
    r#""requirement":{"conditional":{"mode":"include_only_on","days":["sunday"],"seasons":[]}},"#,
    r#""inclusion":{"outcome":"omitted","reason":"not_matched","operator":null},"#,
    r#""theme":null,"needs_review":false,"#,
    r#""content":{"reading":{"role":"gospel_acclamation","own_exchanges":false,"#,
    r#""title":null,"reference":null,"text":"Alleluia","#,
    r#""projected":false,"acclamation":null,"opening":[],"closing":[]}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000105","title":"Gloria","own_title":false,"#,
    r#""requirement":{"conditional":{"mode":"omit_on","days":[],"seasons":["lent"]}},"#,
    r#""inclusion":{"outcome":"omitted","#,
    r#""reason":{"matched":{"day":null,"season":"lent"}},"operator":null},"#,
    r#""theme":null,"needs_review":false,"#,
    r#""content":{"song":{"moment":null,"arrangement":"00000000-0000-4000-8000-000000000904","#,
    r#""identification":{"shown":true,"title":null,"credits":null},"local":null}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000106","title":"Creed","own_title":false,"#,
    r#""requirement":"always","#,
    r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
    r#""theme":"00000000-0000-4000-8000-000000000902","needs_review":false,"#,
    r#""content":{"response_prayer":{"entry":"00000000-0000-4000-8000-000000000701","#,
    r#""header":"hide","chosen":true,"local":null}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000107","title":"Silence","own_title":false,"#,
    r#""requirement":"always","#,
    r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
    r#""theme":null,"needs_review":false,"content":"hold"},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000108","title":"First Reading","own_title":false,"#,
    r#""requirement":"optional","#,
    r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
    r#""theme":null,"needs_review":false,"#,
    r#""content":{"reading":{"role":"first_reading","own_exchanges":false,"#,
    r#""title":null,"reference":null,"text":null,"#,
    r#""projected":false,"acclamation":null,"opening":[],"closing":[]}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000109","title":"Gospel","own_title":false,"#,
    r#""requirement":"required","#,
    r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
    r#""theme":null,"needs_review":false,"#,
    r#""content":{"reading":{"role":"gospel","own_exchanges":false,"#,
    r#""title":null,"reference":null,"text":null,"#,
    r#""projected":false,"acclamation":null,"opening":[],"closing":[]}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000110","title":"Notices","own_title":false,"#,
    r#""requirement":{"conditional":{"mode":"omit_on","#,
    r#""days":["solemnity","feast","weekday"],"#,
    r#""seasons":["advent","christmas","ordinary_time","easter"]}},"#,
    r#""inclusion":{"outcome":"included","reason":"not_matched","operator":null},"#,
    r#""theme":null,"needs_review":false,"#,
    r#""content":{"general_presentation":{"entry":"00000000-0000-4000-8000-000000000702","#,
    r#""context":null,"local":null}}}]},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000002","label":"Every kind","items":["#,
    r#"{"id":"00000000-0000-4000-8000-000000000201","title":"Item","own_title":true,"requirement":"optional","#,
    r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
    r#""theme":null,"needs_review":false,"#,
    r#""content":{"song":{"moment":"Entrance","arrangement":"00000000-0000-4000-8000-000000000904","#,
    r#""identification":{"shown":false,"title":"For today","credits":"Choir"},"#,
    r#""local":{"base":"00000000-0000-4000-8000-000000000906","sections":[{"id":"00000000-0000-4000-8000-000000000041","#,
    r#""label":"Verse","lyrics":"One\n\nTwo"}],"#,
    r#""sequence":[{"id":"00000000-0000-4000-8000-000000000042","#,
    r#""section":"00000000-0000-4000-8000-000000000041"},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000043","#,
    r#""section":"00000000-0000-4000-8000-000000000041"}]}}}}"#,
    r#","#,
    r#"{"id":"00000000-0000-4000-8000-000000000202","title":"Item","own_title":true,"requirement":"optional","#,
    r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
    r#""theme":null,"needs_review":false,"#,
    r#""content":{"reading":{"role":"gospel","own_exchanges":true,"#,
    r#""title":"The holy Gospel","#,
    r#""reference":"Lk 2","text":"In those days","projected":true,"#,
    r#""acclamation":{"speaker":"all","text":"Alleluia"},"#,
    r#""opening":[{"id":"00000000-0000-4000-8000-000000000051","#,
    r#""prompt":{"speaker":"lector","text":"The Lord be with you"},"#,
    r#""response":{"speaker":"all","text":"And with"}}],"#,
    r#""closing":[{"id":"00000000-0000-4000-8000-000000000052","prompt":null,"#,
    r#""response":{"speaker":"all","text":"Praise to you"}}]}}}"#,
    r#","#,
    r#"{"id":"00000000-0000-4000-8000-000000000203","title":"Item","own_title":true,"requirement":"optional","#,
    r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
    r#""theme":null,"needs_review":false,"#,
    r#""content":{"psalm":{"header":{"own":"Psalm 98"},"reference":"Ps 98","#,
    r#""refrain":"All the ends of the earth","verses":["#,
    r#"{"id":"00000000-0000-4000-8000-000000000071","text":"Sing"},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000072","text":""}],"projected":true}}}"#,
    r#","#,
    r#"{"id":"00000000-0000-4000-8000-000000000204","title":"Item","own_title":true,"requirement":"always","#,
    r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
    r#""theme":null,"needs_review":false,"#,
    r#""content":{"response_prayer":{"entry":null,"header":"hide","chosen":false,"#,
    r#""local":{"base":null,"content":{"role":"greeting","language":"English","#,
    r#""header":"inherit","exchanges":[{"id":"00000000-0000-4000-8000-000000000050","#,
    r#""prompt":null,"response":{"speaker":"all","text":"Amen"}}]}}}}}"#,
    r#","#,
    r#"{"id":"00000000-0000-4000-8000-000000000205","title":"Item","own_title":true,"requirement":"optional","#,
    r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
    r#""theme":null,"needs_review":false,"#,
    r#""content":{"general_presentation":{"entry":null,"context":"After Communion","#,
    r#""local":{"base":null,"content":{"purpose":null,"auto_play_seconds":8,"slides":["#,
    r#"{"id":"00000000-0000-4000-8000-000000000060","auto_play_seconds":null,"#,
    r#""content":{"text":{"header":null,"body":"Bake sale","footer":null}}}]}}}}}"#,
    r#","#,
    r#"{"id":"00000000-0000-4000-8000-000000000206","title":"Item","own_title":true,"requirement":"always","#,
    r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
    r#""theme":null,"needs_review":false,"#,
    r#""content":"hold"}"#,
    r#","#,
    r#"{"id":"00000000-0000-4000-8000-000000000007","title":"Item 7","own_title":true,"#,
    r#""requirement":"always","#,
    r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
    r#""theme":null,"needs_review":false,"content":"blackout"}"#,
    r#","#,
    r#"{"id":"00000000-0000-4000-8000-000000000008","title":"Item 8","own_title":true,"#,
    r#""requirement":"always","#,
    r#""inclusion":{"outcome":"included","reason":"unconditional","operator":null},"#,
    r#""theme":null,"needs_review":false,"content":{"custom_sequence":["#,
    r#"{"id":"00000000-0000-4000-8000-000000000081","content":{"response":{"#,
    r#""header":"inherit","response":{"speaker":"all","text":"Amen"}}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000082","content":{"slide":{"#,
    r#""text":{"header":null,"body":"Light","footer":null}}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000083","content":{"prompt":{"#,
    r#""speaker":"lector","text":"Please stand"}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000084","content":{"wait":{"#,
    r#""label":"Procession"}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000085","content":{"hold":{"label":null}}},"#,
    r#"{"id":"00000000-0000-4000-8000-000000000086","content":{"blackout":{"#,
    r#""label":null}}}]}}"#,
    r#"]}]}"#,
);

#[test]
fn the_stored_form_of_a_full_plan_still_loads() {
    let content = decode(FULL_PLAN).expect("the stored plan is read");
    assert_eq!(content.sections.sections().len(), 2);
    let celebration: CelebrationId = "00000000-0000-4000-8000-000000000911".parse().expect("id");
    let revision: RevisionId = "00000000-0000-4000-8000-000000000912".parse().expect("id");
    let celebration = stand_in(celebration, revision).expect("a Celebration");
    let plan: MassPlanId = "00000000-0000-4000-8000-000000000913".parse().expect("id");
    let loaded = checked(plan, revision, &celebration, content, ArchiveState::Active);
    assert!(loaded.is_ok(), "{loaded:?}");
}

/// The other two appearances a title cue is stored with.
const OTHER_APPEARANCES: [&str; 2] = [
    r#""inherit""#,
    r#"{"theme":"00000000-0000-4000-8000-000000000902"}"#,
];

#[test]
fn a_title_cue_stored_without_a_background_still_loads() {
    let start = FULL_PLAN.find(r#""appearance":"#).expect("the cue");
    let end = FULL_PLAN.find(r#","bindings":"#).expect("what follows it");
    let (before, after) = (&FULL_PLAN[..start], &FULL_PLAN[end..]);
    for appearance in OTHER_APPEARANCES {
        let stored = format!(r#"{before}"appearance":{appearance}}}{after}"#);
        assert!(decode(&stored).is_some(), "{appearance}");
    }
}
