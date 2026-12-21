// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Fuzz harnesses. `cargo test` replays a bounded run; `cargo bolero test fuzz_parse` fuzzes.

use fits_header::Header;

/// Invariant: any run of 80-byte cards parses without panic, and the parsed header re-serializes
/// to a 2880-multiple block that parses back to an equal header. Cards are generated whole, so
/// every input reaches the per-card parse branches (a bare `Vec<u8>` caps at 64 bytes, under one card).
#[test]
fn fuzz_parse() {
    bolero::check!()
        .with_type::<Vec<[u8; 80]>>()
        .with_iterations(32)
        .for_each(|cards| {
            let bytes = cards.concat();
            let header = Header::parse(&bytes).unwrap();
            let out = header.to_header_bytes();
            assert_eq!(out.len() % 2880, 0);
            assert_eq!(Header::parse(&out).unwrap(), header);
        });
}

/// Invariant: a printable-ASCII string value set under a plain keyword reads back unchanged after
/// a serialize/parse round trip. The key is `K` plus up to 7 of `[A-Z0-9]`, so it is always valid
/// and never collides with a reserved name (none starts with `K`); `set` runs on every iteration.
#[test]
fn fuzz_set_then_reparse() {
    const KEY_CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    bolero::check!()
        .with_type::<(Vec<u8>, Vec<u8>)>()
        .with_iterations(128)
        .for_each(|(key_bytes, value_bytes)| {
            let mut key = String::from("K");
            key.extend(
                key_bytes
                    .iter()
                    .take(7)
                    .map(|b| KEY_CHARS[usize::from(*b) % KEY_CHARS.len()] as char),
            );
            let value: String = value_bytes
                .iter()
                .map(|b| (b' ' + b % 95) as char)
                .collect::<String>()
                .trim_end()
                .to_string();
            let mut header = Header::new();
            header.set(key.as_str(), value.as_str()).unwrap();
            let reparsed = Header::parse(&header.to_header_bytes()).unwrap();
            let expected = Some(value.as_str()).filter(|v| !v.is_empty());
            assert_eq!(reparsed.get_str(key.as_str()).unwrap(), expected);
        });
}
