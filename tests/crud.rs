// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! US2 — strict CRUD.

mod common;
use common::build;
use fits_header::{FitsError, Header, Key, RecordKind};

#[test]
fn set_updates_and_appends() {
    let mut h = Header::new();
    h.set("GAIN", 100).unwrap();
    h.set("GAIN", 120).unwrap();
    assert_eq!(h.get::<i64>("GAIN").unwrap(), Some(120));
    assert_eq!(h.count("GAIN"), 1);

    h.set("FILTER", "Ha").unwrap();
    assert_eq!(h.get_str("FILTER").unwrap(), Some("Ha"));
}

#[test]
fn ambiguity_and_occurrence() {
    let mut h = Header::new();
    h.append("GAIN", 100).unwrap();
    h.append("GAIN", 200).unwrap();

    assert!(matches!(
        h.get::<i64>("GAIN"),
        Err(FitsError::AmbiguousKeyword { count: 2, .. })
    ));
    assert!(matches!(
        h.set("GAIN", 5),
        Err(FitsError::AmbiguousKeyword { .. })
    ));
    assert!(matches!(
        h.remove("GAIN"),
        Err(FitsError::AmbiguousKeyword { .. })
    ));

    assert_eq!(h.get::<i64>(("GAIN", 1)).unwrap(), Some(200));
    h.set(("GAIN", 1), 250).unwrap();
    assert_eq!(h.get::<i64>(("GAIN", 1)).unwrap(), Some(250));
    assert_eq!(h.get::<i64>(("GAIN", 0)).unwrap(), Some(100));

    assert!(h.remove(("GAIN", 0)).unwrap());
    assert_eq!(h.count("GAIN"), 1);
}

#[test]
fn history_append_and_get_all() {
    let mut h = Header::new();
    h.append("HISTORY", "one").unwrap();
    h.append("HISTORY", "two").unwrap();
    assert_eq!(
        h.get_all::<String>("HISTORY"),
        vec!["one".to_string(), "two".to_string()]
    );
    assert_eq!(h.count("HISTORY"), 2);
}

#[test]
fn atomic_batch_rejection() {
    let mut h = Header::new();
    h.set("A", 1).unwrap();
    let before = h.clone();

    let r = h.set_many([("B", 2), ("TOOLONGKEY", 3)]);
    assert!(matches!(r, Err(FitsError::KeywordTooLong { .. })));
    assert_eq!(h, before, "batch must be all-or-nothing");

    h.set_many([("B", 2), ("C", 3)]).unwrap();
    assert_eq!(h.get::<i64>("B").unwrap(), Some(2));
    assert_eq!(h.get::<i64>("C").unwrap(), Some(3));
}

#[test]
fn lowercase_rejected_but_raw_allowed() {
    let mut h = Header::new();
    assert!(matches!(
        h.set("obj", "x"),
        Err(FitsError::InvalidKeyword { .. })
    ));
    h.set_raw("obj", "x").unwrap();
    assert_eq!(h.get_str("obj").unwrap(), Some("x"));
}

#[test]
fn occurrence_out_of_range() {
    let mut h = Header::new();
    h.set("A", 1).unwrap();
    assert!(matches!(
        h.set(("A", 3), 9),
        Err(FitsError::OccurrenceOutOfRange { .. })
    ));
}

/// Compile-time contract: callers box and share `FitsError` across threads, so a new field must
/// keep it `Error + Send + Sync + Clone + 'static`.
#[test]
fn fits_error_keeps_its_public_trait_bounds() {
    fn assert_traits<T: std::error::Error + Send + Sync + Clone + 'static>() {}
    assert_traits::<FitsError>();
}

#[test]
fn set_comment_and_bool() {
    let mut h = Header::new();
    h.set("EXTEND", true).unwrap();
    assert_eq!(h.get::<bool>("EXTEND").unwrap(), Some(true));
    h.set_comment("EXTEND", "may contain extensions").unwrap();
    assert_eq!(h.cards()[0].comment(), Some("may contain extensions"));
}

#[test]
fn hierarch_values_support_strict_crud_and_preserve_raw_cards() {
    let bytes = build(&[
        "HIERARCH ESO DET DIT =               10.0 / integration time",
        "HIERARCH INSTRUMENT = 'Camera A' / detector",
        "UNKNOWN CARD",
    ]);

    let original = Header::parse(&bytes).unwrap();
    assert_eq!(original.cards()[0].keyword(), Some("ESO DET DIT"));
    assert_eq!(original.count("ESO DET DIT"), 0);
    assert_eq!(
        original.get::<f64>(Key::hierarch("ESO DET DIT")).unwrap(),
        Some(10.0)
    );
    assert_eq!(
        original.get_str(Key::hierarch("INSTRUMENT")).unwrap(),
        Some("Camera A")
    );
    assert_eq!(original.to_header_bytes(), bytes);

    let mut header = original;
    header.set(Key::hierarch("INSTRUMENT"), "Camera B").unwrap();
    assert_eq!(
        header.get_str(Key::hierarch("INSTRUMENT")).unwrap(),
        Some("Camera B")
    );

    let updated = header.to_header_bytes();
    assert_eq!(
        &updated[80..160],
        format!("{:<80}", "HIERARCH INSTRUMENT = 'Camera B' / detector").as_bytes(),
        "edited value retains HIERARCH card layout and comment"
    );
    assert_eq!(
        &updated[..80],
        &bytes[..80],
        "untouched ESO card stays verbatim"
    );
    assert_eq!(
        &updated[160..240],
        &bytes[160..240],
        "opaque card stays verbatim"
    );
    assert!(header.remove(Key::hierarch("INSTRUMENT")).unwrap());
    assert_eq!(header.get_str(Key::hierarch("INSTRUMENT")).unwrap(), None);

    header.set(Key::hierarch("TELESCOPE"), "Scope").unwrap();
    assert_eq!(
        header.get_str(Key::hierarch("TELESCOPE")).unwrap(),
        Some("Scope")
    );
}

#[test]
fn hierarch_string_values_trim_fits_field_padding() {
    let header = Header::parse(&build(&["HIERARCH INSTRUMENT = 'ABC     '"])).unwrap();
    assert_eq!(
        header.get_str(Key::hierarch("INSTRUMENT")).unwrap(),
        Some("ABC")
    );
}

#[test]
fn hierarch_value_must_fit_one_card() {
    let mut header = Header::new();
    assert!(matches!(
        header.set(Key::hierarch("LONG VALUE"), "x".repeat(80)),
        Err(FitsError::HierarchCardTooLong { .. })
    ));
    assert_eq!(
        header.count("LONG VALUE"),
        0,
        "rejected value was not appended"
    );
}

#[test]
fn duplicate_hierarch_names_are_ambiguous() {
    let mut header = Header::parse(&build(&[
        "HIERARCH ESO DET DIT = 10.0",
        "HIERARCH ESO DET DIT = 11.0",
    ]))
    .unwrap();
    assert!(matches!(
        header.get::<f64>(Key::hierarch("ESO DET DIT")),
        Err(FitsError::AmbiguousKeyword { count: 2, .. })
    ));
    assert_eq!(
        header
            .get::<f64>(Key::hierarch_occurrence("ESO DET DIT", 1))
            .unwrap(),
        Some(11.0)
    );
    assert!(matches!(
        header.remove(Key::hierarch("ESO DET DIT")),
        Err(FitsError::AmbiguousKeyword { count: 2, .. })
    ));
}

/// How many `HIERARCH` records carry exactly this keyword.
fn hierarch_count(header: &Header, name: &str) -> usize {
    header
        .cards()
        .iter()
        .filter(|r| matches!(&r.kind, RecordKind::Hierarch { keyword, .. } if keyword == name))
        .count()
}

#[test]
fn hierarch_set_replaces_cards_with_continuation_ampersands_or_repeated_spaces() {
    for (card, name) in [
        ("HIERARCH ESO OBS NAME = 'abc&'", "ESO OBS NAME"),
        ("HIERARCH ESO  DET NDIT = 5", "ESO DET NDIT"),
    ] {
        let mut header = Header::parse(&build(&[card])).unwrap();
        assert!(
            header.get::<String>(Key::hierarch(name)).unwrap().is_some(),
            "{card} is addressable by its collapsed name"
        );
        header.set(Key::hierarch(name), "x").unwrap();
        assert_eq!(hierarch_count(&header, name), 1, "replaces {card}");
        assert_eq!(header.get_str(Key::hierarch(name)).unwrap(), Some("x"));
    }
}

#[test]
fn hierarch_names_follow_eso_keyword_charset() {
    let mut header = Header::new();
    for invalid in ["telescope", "A=B", "ESO / DET", "ESO 'DET'"] {
        assert!(matches!(
            header.set(Key::hierarch(invalid), "value"),
            Err(FitsError::InvalidKeyword { .. })
        ));
    }
    header.set(Key::hierarch("TELESCOPE"), "Scope").unwrap();
    assert_eq!(hierarch_count(&header, "TELESCOPE"), 1);
}

#[test]
fn standard_and_hierarch_keyword_names_have_separate_counts_and_get_all() {
    let mut header = Header::new();
    header.set("TELESCOP", "standard").unwrap();
    header
        .set(Key::hierarch("TELESCOP"), "hierarchical")
        .unwrap();
    assert_eq!(header.count("TELESCOP"), 1);
    assert_eq!(header.get_all::<String>("TELESCOP"), ["standard"]);
    assert_eq!(
        header.get_str(Key::hierarch("TELESCOP")).unwrap(),
        Some("hierarchical")
    );
}

#[test]
fn malformed_hierarch_card_without_equals_stays_opaque() {
    let bytes = build(&["HIERARCH ESO DET DIT 10.0 / note x=y"]);
    let header = Header::parse(&bytes).unwrap();
    assert_eq!(header.cards().len(), 1);
    assert!(matches!(header.cards()[0].kind, RecordKind::Opaque { .. }));
    assert_eq!(header.to_header_bytes(), bytes);
}
