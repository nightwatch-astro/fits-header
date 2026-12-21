// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Round-trip properties: byte-exact for untouched cards, semantic equality after parse.

use fits_header::Header;
use proptest::prelude::*;
use std::collections::HashSet;

const RESERVED: &[&str] = &[
    "END", "SIMPLE", "BITPIX", "NAXIS", "COMMENT", "HISTORY", "CONTINUE", "LONGSTRN",
];

fn keyword() -> impl Strategy<Value = String> {
    "[A-Z][A-Z0-9]{0,6}".prop_filter("reserved", |k| {
        !RESERVED.contains(&k.as_str()) && !k.starts_with("NAXIS")
    })
}

fn value() -> impl Strategy<Value = String> {
    // Printable ASCII, no trailing spaces (which a FITS string value drops).
    "[ -~]{0,60}".prop_map(|s| s.trim_end().to_string())
}

fn build(entries: &[(String, String)]) -> Header {
    let mut h = Header::new();
    let mut seen = HashSet::new();
    for (k, v) in entries {
        if seen.insert(k.clone()) {
            h.set(k.as_str(), v.as_str()).unwrap();
        }
    }
    h
}

/// Cards that need no re-layout: every entry fits one card, so edits never add `LONGSTRN`.
fn short_value() -> impl Strategy<Value = String> {
    "[ -&(-~]{0,40}".prop_map(|s| s.trim_end().to_string())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Invariant: `parse(to_header_bytes(h)) == h`, with 80-byte cards and 2880-byte padding.
    #[test]
    fn semantic_roundtrip(entries in prop::collection::vec((keyword(), value()), 0..15)) {
        let h = build(&entries);
        let out = h.to_header_bytes();
        prop_assert_eq!(out.len() % 80, 0);
        prop_assert_eq!(out.len() % 2880, 0);
        let re = Header::parse(&out).unwrap();
        prop_assert_eq!(&h, &re);
    }

    /// Invariant: strings past one card (CONTINUE runs, doubled quotes, trailing `&`) read back
    /// unchanged. The writer adds one `LONGSTRN` card when it splits, so compare values, not headers.
    #[test]
    fn long_values_roundtrip(
        entries in prop::collection::vec((keyword(), "[ -~]{0,300}".prop_map(|s| s.trim_end().to_string())), 0..5),
    ) {
        let h = build(&entries);
        let re = Header::parse(&h.to_header_bytes()).unwrap();
        for record in h.iter() {
            let name = record.keyword().unwrap();
            prop_assert_eq!(re.get_str(name).unwrap(), record.str_content().filter(|v| !v.is_empty()), "{}", name);
        }
    }

    /// Invariant: an unmodified parsed header re-serializes to identical bytes.
    #[test]
    fn byte_exact_reserialize(entries in prop::collection::vec((keyword(), value()), 0..15)) {
        let bytes = build(&entries).to_header_bytes();
        prop_assert_eq!(Header::parse(&bytes).unwrap().to_header_bytes(), bytes);
    }

    /// Invariant: editing one keyword leaves every other card byte-for-byte unchanged.
    #[test]
    fn edit_leaves_other_cards_byte_exact(
        entries in prop::collection::vec((keyword(), short_value()), 1..12),
        pick in any::<prop::sample::Index>(),
        new_value in short_value(),
    ) {
        let original_bytes = build(&entries).to_header_bytes();
        let mut h = Header::parse(&original_bytes).unwrap();
        let target = pick.index(h.cards().len());
        let name = h.cards()[target].keyword().unwrap().to_string();
        h.set(name.as_str(), new_value.as_str()).unwrap();
        let edited = h.to_header_bytes();
        for card in 0..h.cards().len() {
            if card != target {
                prop_assert_eq!(
                    &edited[card * 80..(card + 1) * 80],
                    &original_bytes[card * 80..(card + 1) * 80],
                    "card {} changed", card
                );
            }
        }
        let reread = Header::parse(&edited).unwrap();
        prop_assert_eq!(
            reread.get_str(name.as_str()).unwrap(),
            Some(new_value.as_str()).filter(|v| !v.is_empty())
        );
    }

    /// Invariant: integers and finite floats read back exactly what was set.
    #[test]
    fn numbers_roundtrip(i in any::<i64>(), x in any::<f64>().prop_filter("finite", |x| x.is_finite())) {
        let mut h = Header::new();
        h.set("INT", i).unwrap();
        h.set("FLT", x).unwrap();
        let re = Header::parse(&h.to_header_bytes()).unwrap();
        prop_assert_eq!(re.get::<i64>("INT").unwrap(), Some(i));
        prop_assert_eq!(re.get::<f64>("FLT").unwrap(), Some(x));
    }
}
