// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Fuzz harnesses. `cargo test` replays a bounded run; `cargo bolero test fuzz_parse` fuzzes.

use fits_header::Header;

/// Invariant: arbitrary bytes never panic the parser, and a parsed header re-serializes to a
/// 2880-multiple block that parses back to an equal header.
#[test]
fn fuzz_parse() {
    bolero::check!()
        .with_type::<Vec<u8>>()
        .with_iterations(128)
        .for_each(|bytes| {
            let header = Header::parse(bytes).unwrap();
            let out = header.to_header_bytes();
            assert_eq!(out.len() % 2880, 0);
            assert_eq!(Header::parse(&out).unwrap(), header);
        });
}

/// Invariant: a printable-ASCII string value set under a plain keyword reads back unchanged after
/// a serialize/parse round trip. Keywords are reduced to `[A-Z0-9]{1,8}` so most inputs are valid.
#[test]
fn fuzz_set_then_reparse() {
    bolero::check!()
        .with_type::<(String, String)>()
        .with_iterations(128)
        .for_each(|(key, value)| {
            let value: String = value
                .chars()
                .filter(|c| (' '..='~').contains(c))
                .collect::<String>()
                .trim_end()
                .to_string();
            let key: String = key
                .chars()
                .filter(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
                .take(8)
                .collect();
            let reserved = ["", "END", "COMMENT", "HISTORY", "CONTINUE", "LONGSTRN"];
            if reserved.contains(&key.as_str()) {
                return;
            }
            let mut header = Header::new();
            header.set(key.as_str(), value.as_str()).unwrap();
            let reparsed = Header::parse(&header.to_header_bytes()).unwrap();
            let expected = Some(value.as_str()).filter(|v| !v.is_empty());
            assert_eq!(reparsed.get_str(key.as_str()).unwrap(), expected);
        });
}
