// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `card_room` and `Header::set_trimming_comment`. Ported from PlateVault's patched-copy
//! tests (`crates/metadata/fits/src/patch.rs`) so the behavior they pinned stays pinned.

mod common;
use common::build;
use fits_header::{card_room, FitsError, Header, Key, Value, BLOCK_LEN, CARD_LEN};

const SIMPLE: &str = "SIMPLE  =                    T";
const NAXIS: &str = "NAXIS   =                    2";

fn text(s: &str) -> Value {
    Value::Str(s.to_owned())
}

/// The trimmed cards of a header block, up to `END`.
fn cards(bytes: &[u8]) -> Vec<String> {
    bytes
        .chunks(CARD_LEN)
        .map(|card| String::from_utf8_lossy(card).trim_end().to_owned())
        .take_while(|card| card != "END")
        .collect()
}

fn parsed(cards: &[&str]) -> Header {
    Header::parse(&build(cards)).unwrap()
}

#[test]
fn room_standard_string_pads_to_eight_and_doubles_quotes() {
    // `KEYWORD = ` (10) + quotes (2) + max(len, 8)
    assert_eq!(card_room("OBJECT", &text("M31")), Some(80 - 10 - 10));
    assert_eq!(card_room("OBJECT", &text("NGC 7000")), Some(60));
    assert_eq!(card_room("OBJECT", &text("NGC 70001")), Some(59));
    assert_eq!(
        card_room("OBJECT", &text("it's")),
        Some(80 - 10 - 10),
        "'' still under 8"
    );
    assert_eq!(
        card_room("OBJECT", &text("a'b'c'd'e")),
        Some(80 - 10 - 2 - 13)
    );
}

#[test]
fn room_literal_right_aligns_to_twenty() {
    assert_eq!(
        card_room("EXPTIME", &Value::Literal("300.0".into())),
        Some(50)
    );
    assert_eq!(
        card_room("EXPTIME", &Value::Literal("1".repeat(25))),
        Some(45)
    );
}

#[test]
fn room_hierarch_uses_its_long_name() {
    // `HIERARCH ` (9) + name + ` = ` (3) + value
    let key = Key::hierarch("TELESCOPE");
    assert_eq!(
        card_room(key.clone(), &text("RedCat 51")),
        Some(80 - 12 - 9 - 11)
    );
    assert_eq!(
        card_room(key, &Value::Literal("10.0".into())),
        Some(80 - 12 - 9 - 4)
    );
}

#[test]
fn room_is_none_when_the_value_alone_does_not_fit() {
    assert_eq!(card_room("OBJECT", &text(&"x".repeat(68))), Some(0));
    assert_eq!(card_room("OBJECT", &text(&"x".repeat(69))), None);
    assert_eq!(
        card_room(Key::hierarch("TELESCOPE"), &text(&"x".repeat(60))),
        None
    );
}

#[test]
fn room_ignores_the_occurrence() {
    assert_eq!(
        card_room(("OBJECT", 3), &text("M31")),
        card_room("OBJECT", &text("M31"))
    );
}

/// NINA's `OBJECT` comment leaves 35 characters for the value: a longer value that fits a
/// card on its own keeps the comment cut to the room left, and one with no room left loses
/// it. Nothing is continued.
#[test]
fn a_card_comment_never_refuses_a_value_that_fits_a_card() {
    let nina = "OBJECT  = 'NGC 7000'           / Name of the object of interest";
    let source = [SIMPLE, NAXIS, nina, "EXPTIME =                300.0"];
    let heart = "Heart and Soul Nebulae (IC 1805 / IC 1848)";
    let mut header = parsed(&source);
    header.set_trimming_comment("OBJECT", heart).unwrap();
    let bytes = header.to_header_bytes();
    let card = format!("OBJECT  = '{heart}' / Name of the object of");
    assert_eq!(
        cards(&bytes),
        [SIMPLE, NAXIS, &card, "EXPTIME =                300.0"]
    );
    assert_eq!(
        Header::parse(&bytes).unwrap().get_str("OBJECT").unwrap(),
        Some(heart)
    );

    let longest = "x".repeat(68);
    let mut header = parsed(&source);
    header
        .set_trimming_comment("OBJECT", longest.as_str())
        .unwrap();
    let bytes = header.to_header_bytes();
    let card = format!("OBJECT  = '{longest}'");
    // Unlike PlateVault's hand-rolled copy, the card keeps its place.
    assert_eq!(
        cards(&bytes),
        [SIMPLE, NAXIS, &card, "EXPTIME =                300.0"]
    );
    assert_eq!(bytes.len(), BLOCK_LEN, "one card each, never CONTINUE");
}

#[test]
fn a_comment_that_fits_is_kept_untouched() {
    let mut header = parsed(&[SIMPLE, "OBJECT  = 'NGC 7000' / target"]);
    header.set_trimming_comment("OBJECT", "M 31").unwrap();
    assert_eq!(header.cards()[1].comment(), Some("target"));
    assert_eq!(header.get_str("OBJECT").unwrap(), Some("M 31"));
}

#[test]
fn a_cut_comment_ends_on_a_word_and_a_single_long_word_is_cut_at_the_room() {
    // room for "X"*40: 80-10-42 = 28; comment room 25
    let value = "X".repeat(40);
    let mut header = parsed(&["OBJECT  = 'a' / alpha beta gamma delta epsilon zeta"]);
    header
        .set_trimming_comment("OBJECT", value.as_str())
        .unwrap();
    assert_eq!(header.cards()[0].comment(), Some("alpha beta gamma delta"));

    let mut header = parsed(&["OBJECT  = 'a' / supercalifragilisticexpialidocious_long"]);
    header
        .set_trimming_comment("OBJECT", value.as_str())
        .unwrap();
    assert_eq!(
        header.cards()[0].comment(),
        Some("supercalifragilisticexpia")
    );
}

/// What no fixed-format card holds on its own is refused, never continued, and the header
/// is unchanged.
#[test]
fn a_value_no_card_can_hold_is_refused_and_leaves_the_header_unchanged() {
    let mut header = parsed(&[SIMPLE, NAXIS, "OBJECT  = 'M 31' / keep"]);
    let before = header.clone();
    let err = header
        .set_trimming_comment("OBJECT", "x".repeat(69).as_str())
        .unwrap_err();
    assert_eq!(
        err,
        FitsError::ValueTooLong {
            keyword: "OBJECT".into()
        }
    );
    assert_eq!(header, before);
}

#[test]
fn an_absent_key_is_added_like_set() {
    let mut header = parsed(&[SIMPLE]);
    header.set_trimming_comment("OBJECT", "M31").unwrap();
    assert_eq!(header.get_str("OBJECT").unwrap(), Some("M31"));
    assert_eq!(header.cards()[1].comment(), None);
}

#[test]
fn an_occurrence_key_addresses_one_card_and_a_bare_duplicate_is_ambiguous() {
    let mut header = parsed(&["FLENGTH = 1.0 / a", "FLENGTH = 2.0 / b"]);
    assert!(matches!(
        header.set_trimming_comment("FLENGTH", 3.0),
        Err(FitsError::AmbiguousKeyword { .. })
    ));
    header.set_trimming_comment(("FLENGTH", 1), 3.0).unwrap();
    assert_eq!(header.get::<f64>(("FLENGTH", 0)).unwrap(), Some(1.0));
    assert_eq!(header.get::<f64>(("FLENGTH", 1)).unwrap(), Some(3.0));
    assert_eq!(header.cards()[1].comment(), Some("b"));
}

/// A `HIERARCH TELESCOPE` card takes the new value, keeping its comment; the other cards
/// keep their bytes.
#[test]
fn a_hierarch_card_keeps_its_comment_and_every_other_card_its_bytes() {
    let source = build(&[
        SIMPLE,
        NAXIS,
        "HIERARCH TELESCOPE = 'Samyang 135' / scope",
        "HIERARCH ESO DET DIT = 10.0 / s",
        "FILTER  = 'Ha      '",
    ]);
    let mut header = Header::parse(&source).unwrap();
    header
        .set_trimming_comment(Key::hierarch("TELESCOPE"), "RedCat 51")
        .unwrap();
    let out = header.to_header_bytes();
    assert_eq!(
        cards(&out),
        [
            SIMPLE,
            NAXIS,
            "HIERARCH TELESCOPE = 'RedCat 51' / scope",
            "HIERARCH ESO DET DIT = 10.0 / s",
            "FILTER  = 'Ha      '",
        ]
    );
    for untouched in [0, 1, 3, 4] {
        let range = untouched * CARD_LEN..(untouched + 1) * CARD_LEN;
        assert_eq!(out[range.clone()], source[range], "card {untouched}");
    }
}

#[test]
fn a_hierarch_comment_is_trimmed_to_fit_the_new_value() {
    let mut header = parsed(&["HIERARCH TELESCOPE = 'A' / a fairly long scope comment here"]);
    // 80 - 12 - 9 - (2 + 40) = 17 room: comment gets 14
    let value = "V".repeat(40);
    header
        .set_trimming_comment(Key::hierarch("TELESCOPE"), value.as_str())
        .unwrap();
    let out = header.to_header_bytes();
    assert!(Header::parse(&out).is_ok());
    assert_eq!(header.cards()[0].comment(), Some("a fairly long"));
    assert_eq!(
        Header::parse(&out)
            .unwrap()
            .get_str(Key::hierarch("TELESCOPE"))
            .unwrap(),
        Some(value.as_str())
    );
}

#[test]
fn a_hierarch_value_too_long_leaves_the_card_and_its_comment_alone() {
    let mut header = parsed(&["HIERARCH TELESCOPE = 'A' / scope"]);
    let before = header.clone();
    assert!(matches!(
        header.set_trimming_comment(Key::hierarch("TELESCOPE"), "V".repeat(60).as_str()),
        Err(FitsError::ValueTooLong { .. })
    ));
    assert_eq!(header, before);
}

#[test]
fn a_refused_set_leaves_a_comment_that_would_have_been_trimmed() {
    // A parsed card whose keyword `set` rejects: the comment must not be lost.
    let mut header = parsed(&["pi.name = 'a' / a comment that needs trimming"]);
    let before = header.clone();
    let value = "x".repeat(60);
    assert!(matches!(
        header.set_trimming_comment("pi.name", value.as_str()),
        Err(FitsError::InvalidKeyword { .. })
    ));
    assert_eq!(header, before);
    assert_eq!(
        header.cards()[0].comment(),
        Some("a comment that needs trimming")
    );
}
