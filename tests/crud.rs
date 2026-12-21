// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! US2 — strict CRUD.

mod common;
use common::build;
use fits_header::{FitsError, Fixed, Header, IntoValue, Key, Literal, RecordKind};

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

/// Every `Into<Key>` form in the API contract selects the same card: `&str`, `String`, `&String`
/// and the `(name, occurrence)` tuples over each. The key is passed to `get`, `set` and `remove`.
#[test]
fn every_key_form_selects_the_card() {
    let name = "GAIN".to_string();
    let unique = "EXPTIME".to_string();
    let mut h = Header::new();
    h.append("GAIN", 100).unwrap();
    h.append("GAIN", 200).unwrap();
    h.append("EXPTIME", 5).unwrap();

    let read = |h: &Header, key: Key| h.get::<i64>(key).unwrap();
    assert_eq!(read(&h, "EXPTIME".into()), Some(5));
    assert_eq!(read(&h, unique.clone().into()), Some(5));
    assert_eq!(read(&h, (&unique).into()), Some(5));
    assert_eq!(read(&h, ("GAIN", 1).into()), Some(200));
    assert_eq!(read(&h, (name.clone(), 1).into()), Some(200));
    assert_eq!(read(&h, (&name, 1).into()), Some(200));

    h.set(unique.clone(), 6).unwrap();
    assert_eq!(h.get::<i64>("EXPTIME").unwrap(), Some(6));
    h.set(&unique, 7).unwrap();
    assert_eq!(h.get::<i64>("EXPTIME").unwrap(), Some(7));
    h.set((name.clone(), 1), 201).unwrap();
    assert_eq!(h.get::<i64>(("GAIN", 1)).unwrap(), Some(201));
    h.set((&name, 0), 101).unwrap();
    assert_eq!(h.get::<i64>(("GAIN", 0)).unwrap(), Some(101));

    assert!(h.remove((&name, 1)).unwrap());
    assert!(h.remove(unique).unwrap());
    assert_eq!((h.count("GAIN"), h.count("EXPTIME")), (1, 0));
}

/// Every `IntoValue` input type the API accepts is written as the expected card text, read back
/// through the public setter: all integer widths, both float widths, `bool` and the string forms.
#[test]
fn every_value_type_is_written_as_its_card_text() {
    fn written(value: impl IntoValue) -> Option<String> {
        let mut h = Header::new();
        h.set("K", value).unwrap();
        h.get::<String>("K").unwrap()
    }
    let text = "s".to_string();
    let table: [(Option<String>, &str); 20] = [
        (written(-1i8), "-1"),
        (written(-2i16), "-2"),
        (written(-3i32), "-3"),
        (written(-4i64), "-4"),
        (written(-5isize), "-5"),
        (written(1u8), "1"),
        (written(2u16), "2"),
        (written(3u32), "3"),
        (written(4u64), "4"),
        (written(5usize), "5"),
        (written(2.5f32), "2.5"),
        (written(2.5f64), "2.5"),
        (written(120.0f64), "120.0"),
        (written(true), "T"),
        (written(false), "F"),
        (written("s"), "s"),
        (written(text.clone()), "s"),
        (written(&text), "s"),
        (written(Fixed(1.5, 3)), "1.500"),
        (written(Literal("007")), "007"),
    ];
    for (got, expected) in table {
        assert_eq!(got.as_deref(), Some(expected));
    }

    let mut h = Header::new();
    h.set("K", 2.5f32).unwrap();
    assert_eq!(h.get::<f32>("K").unwrap(), Some(2.5));
}
