// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Round-trip properties: byte-exact for untouched cards, semantic equality after parse.

use fits_header::Header;
use proptest::prelude::*;
use proptest::test_runner::RngSeed;
use std::collections::HashSet;

/// `cases` per property with a pinned RNG seed, so every PR run replays the same inputs. Set
/// `FITS_HEADER_RANDOM_SEED` (any value) for stress runs to draw a fresh random seed instead; a
/// `PROPTEST_RNG_SEED` from the environment still wins.
fn pinned(cases: u32) -> ProptestConfig {
    let mut config = ProptestConfig::with_cases(cases);
    if matches!(config.rng_seed, RngSeed::Random)
        && std::env::var_os("FITS_HEADER_RANDOM_SEED").is_none()
    {
        config.rng_seed = RngSeed::Fixed(0x5EED_F175);
    }
    config
}

const RESERVED: &[&str] = &[
    "END", "SIMPLE", "BITPIX", "NAXIS", "COMMENT", "HISTORY", "CONTINUE", "LONGSTRN",
];

fn keyword() -> impl Strategy<Value = String> {
    "[A-Z][A-Z0-9]{0,6}".prop_filter("reserved", |k| {
        !RESERVED.contains(&k.as_str()) && !k.starts_with("NAXIS")
    })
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

/// Values that fit one card: no apostrophe (which doubles when escaped) and at most 40 characters,
/// so the writer never adds `CONTINUE` or `LONGSTRN` and whole-header equality holds. Apostrophe
/// and long-value coverage lives in `long_values_roundtrip`. No trailing spaces (a FITS string drops them).
fn short_value() -> impl Strategy<Value = String> {
    "[ -&(-~]{0,40}".prop_map(|s| s.trim_end().to_string())
}

/// Regression for the long-value property: 35 apostrophes double to 70 characters, which overflows
/// one card, so the writer splits with `CONTINUE` and adds `LONGSTRN`. The value must still read back.
#[test]
fn escaped_value_that_overflows_one_card_reads_back_with_longstrn() {
    let quotes = "'".repeat(35);
    let mut h = Header::new();
    h.set("A", quotes.as_str()).unwrap();
    let re = Header::parse(&h.to_header_bytes()).unwrap();
    assert_eq!(re.get_str("A").unwrap(), Some(quotes.as_str()));
    assert!(re.get_str("LONGSTRN").unwrap().is_some());
}

proptest! {
    #![proptest_config(pinned(32))]

    /// Invariant: `parse(to_header_bytes(h)) == h`, with 80-byte cards and 2880-byte padding.
    #[test]
    fn semantic_roundtrip(entries in prop::collection::vec((keyword(), short_value()), 0..8)) {
        let h = build(&entries);
        let out = h.to_header_bytes();
        prop_assert_eq!(out.len() % 80, 0);
        prop_assert_eq!(out.len() % 2880, 0);
        let re = Header::parse(&out).unwrap();
        prop_assert_eq!(&h, &re);
    }

    /// Invariant: one string past one card (a `CONTINUE` run, with doubled quotes and a possible
    /// trailing `&`) reads back exactly as the caller passed it. The value starts and ends with a
    /// non-space character, which a FITS string would otherwise trim.
    #[test]
    fn long_value_roundtrips(value in "[!-~][ -~]{80,150}[!-~]") {
        let mut h = Header::new();
        h.set("LONG", value.as_str()).unwrap();
        let re = Header::parse(&h.to_header_bytes()).unwrap();
        prop_assert_eq!(re.get_str("LONG").unwrap(), Some(value.as_str()));
    }

    /// Invariant: an unmodified parsed header re-serializes to identical bytes.
    #[test]
    fn byte_exact_reserialize(entries in prop::collection::vec((keyword(), short_value()), 0..8)) {
        let bytes = build(&entries).to_header_bytes();
        prop_assert_eq!(Header::parse(&bytes).unwrap().to_header_bytes(), bytes);
    }

    /// Invariant: editing one keyword leaves every other card byte-for-byte unchanged.
    #[test]
    fn edit_leaves_other_cards_byte_exact(
        entries in prop::collection::vec((keyword(), short_value()), 1..8),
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
