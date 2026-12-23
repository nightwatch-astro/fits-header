// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Fuzz harnesses over raw bytes. Under `cargo test` / nextest each one replays only its committed
//! corpus (`with_iterations(0)` adds no OS-seeded random runs), so a PR run always sees the same
//! inputs. Bolero drops the `fuzz_` prefix for the corpus directory: `tests/__fuzz__/parse/corpus/`
//! and `tests/__fuzz__/set_then_reparse/corpus/`. `cargo bolero test <name>` fuzzes with random
//! inputs; `BOLERO_RANDOM_ITERATIONS=N` adds N random iterations to a plain test run (stress).

use fits_header::Header;

/// Invariant: any bytes parse without panic; the serialized header starts with every complete
/// 80-byte input card before the first `END` (a partial trailing card is dropped), so a parser that
/// discards records fails; and it is a 2880-multiple block that parses back to an equal header. The
/// corpus holds whole-card headers (strings with
/// doubled quotes, `CONTINUE` runs, `HIERARCH`, `COMMENT`, `END`) and unaligned input.
#[test]
fn fuzz_parse() {
    bolero::check!()
        .with_iterations(0)
        .for_each(|bytes: &[u8]| {
            let kept: Vec<u8> = bytes
                .as_chunks::<80>()
                .0
                .iter()
                .take_while(|card| String::from_utf8_lossy(&card[..8]).trim() != "END")
                .flatten()
                .copied()
                .collect();
            let header = Header::parse(bytes).unwrap();
            let out = header.to_header_bytes();
            assert!(out.starts_with(&kept));
            assert_eq!(out.len() % 2880, 0);
            assert_eq!(Header::parse(&out).unwrap(), header);
        });
}

/// Invariant: a printable-ASCII string value set under a plain keyword reads back unchanged after
/// a serialize/parse round trip. Input byte 0 gives the key length (0 to 7); those bytes pick
/// characters of `[A-Z0-9]` after a leading `K`, which is always valid and never collides with a
/// reserved name (none starts with `K`). The remaining bytes are the value: printable ASCII
/// (`0x20..=0x7E`) is kept as is, any other byte maps into that range; `set` runs every time.
#[test]
fn fuzz_set_then_reparse() {
    const KEY_CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    bolero::check!()
        .with_iterations(0)
        .for_each(|bytes: &[u8]| {
            let Some((&key_len, rest)) = bytes.split_first() else {
                return;
            };
            let key_len = usize::from(key_len % 8).min(rest.len());
            let (key_bytes, value_bytes) = rest.split_at(key_len);
            let mut key = String::from("K");
            key.extend(
                key_bytes
                    .iter()
                    .map(|b| KEY_CHARS[usize::from(*b) % KEY_CHARS.len()] as char),
            );
            let value: String = value_bytes
                .iter()
                .map(|&b| match b {
                    b' '..=b'~' => b as char,
                    _ => (b' ' + b % 95) as char,
                })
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
