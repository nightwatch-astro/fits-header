// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Parse a FITS header unit from raw bytes.

use crate::error::Result;
use crate::header::Header;
use crate::record::{RecordKind, Value};
use crate::CARD_LEN;

/// Deprecated free-function alias for [`Header::parse`](crate::Header::parse); use that instead.
#[deprecated(note = "use Header::parse")]
pub fn parse(bytes: &[u8]) -> Result<Header> {
    parse_header(bytes)
}

/// Parse one FITS header unit from raw bytes.
///
/// Reads 80-byte cards in order, stops at `END`, and retains every card (including commentary,
/// `HIERARCH`, and unrecognized cards) so untouched cards serialize verbatim. `CONTINUE` runs are
/// reassembled into a single logical value.
pub(crate) fn parse_header(bytes: &[u8]) -> Result<Header> {
    let cards: Vec<[u8; CARD_LEN]> = bytes.as_chunks::<CARD_LEN>().0.to_vec();

    let mut records = Vec::new();
    let mut i = 0;
    while i < cards.len() {
        let Some(record) = parse_record(&cards, &mut i) else {
            break;
        };
        records.push(record);
        i += 1;
    }

    Ok(Header::from_records(records))
}

/// The keyword field (bytes 0..8) of a card, trimmed.
fn card_keyword(card: &[u8; CARD_LEN]) -> String {
    String::from_utf8_lossy(&card[..8]).trim().to_string()
}

/// Whether `card` is a `CONTINUE` card.
fn is_continue(card: &[u8; CARD_LEN]) -> bool {
    card_keyword(card) == "CONTINUE"
}

/// Parse the record starting at `cards[*i]`, or `None` at the `END` card. On return `*i` is the
/// index of the last card the record consumed (more than one for a `CONTINUE` run).
fn parse_record(cards: &[[u8; CARD_LEN]], i: &mut usize) -> Option<crate::record::Record> {
    let card = cards[*i];
    let keyword = card_keyword(&card);
    if keyword == "END" {
        return None;
    }
    Some(parse_card_record(cards, i, card, keyword))
}

fn parse_card_record(
    cards: &[[u8; CARD_LEN]],
    i: &mut usize,
    card: [u8; CARD_LEN],
    keyword: String,
) -> crate::record::Record {
    if card.get(8) == Some(&b'=') && card.get(9) == Some(&b' ') {
        return parse_value_record(cards, i, keyword);
    }
    if keyword == "COMMENT" || keyword == "HISTORY" {
        let text = String::from_utf8_lossy(&card[8..]).trim_end().to_string();
        return record_from_card(RecordKind::Commentary { keyword, text }, card);
    }
    if keyword.is_empty() {
        return parse_blank_keyword_record(card, keyword);
    }
    if card.starts_with(b"HIERARCH ") {
        if let Some(record) = parse_hierarch_record(cards, i) {
            return record;
        }
    }
    // Malformed HIERARCH, non-standard or stray CONTINUE.
    opaque_record(card)
}

fn record_from_card(kind: RecordKind, card: [u8; CARD_LEN]) -> crate::record::Record {
    crate::record::Record::from_raw(kind, vec![card])
}

fn opaque_record(card: [u8; CARD_LEN]) -> crate::record::Record {
    let text = String::from_utf8_lossy(&card).trim_end().to_string();
    record_from_card(RecordKind::Opaque { text }, card)
}

/// A card with an empty keyword: fully blank is opaque, otherwise commentary.
fn parse_blank_keyword_record(card: [u8; CARD_LEN], keyword: String) -> crate::record::Record {
    let rest = String::from_utf8_lossy(&card[8..]);
    let kind = if rest.trim().is_empty() {
        RecordKind::Opaque {
            text: String::new(),
        }
    } else {
        RecordKind::Commentary {
            keyword,
            text: rest.trim_end().to_string(),
        }
    };
    record_from_card(kind, card)
}

/// A `KEYWORD = value` card: a string (possibly continued) or a literal token.
fn parse_value_record(
    cards: &[[u8; CARD_LEN]],
    i: &mut usize,
    keyword: String,
) -> crate::record::Record {
    let card = cards[*i];
    let field_str = String::from_utf8_lossy(&card[10..]);
    let field = field_str.trim_start();
    if !field.starts_with('\'') {
        let (token, comment) = split_comment(field);
        let kind = RecordKind::Value {
            keyword,
            value: Value::Literal(token.trim().to_string()),
            comment,
        };
        return record_from_card(kind, card);
    }

    // String value — may continue across CONTINUE cards.
    let (mut content, mut comment, mut cont) = parse_string_field(field);
    let mut raw = vec![card];
    while cont && *i + 1 < cards.len() {
        let next = cards[*i + 1];
        if !is_continue(&next) {
            break;
        }
        // Confirmed continuation: drop the '&' marker before appending the next piece.
        content.pop();
        let next_field = String::from_utf8_lossy(&next[10..]);
        let (piece, next_comment, next_cont) = parse_string_field(next_field.trim_start());
        content.push_str(&piece);
        if next_comment.is_some() {
            comment = next_comment;
        }
        cont = next_cont;
        raw.push(next);
        *i += 1;
    }
    let content = content.trim_end().to_string();
    crate::record::Record::from_raw(
        RecordKind::Value {
            keyword,
            value: Value::Str(content),
            comment,
        },
        raw,
    )
}

/// A `HIERARCH` card with its `CONTINUE` run. `None` when the card is malformed, so the caller
/// keeps it opaque.
fn parse_hierarch_record(cards: &[[u8; CARD_LEN]], i: &mut usize) -> Option<crate::record::Record> {
    let card = cards[*i];
    let next_is_continue = cards.get(*i + 1).is_some_and(is_continue);
    let (keyword, (mut value, mut comment), continues) =
        parse_hierarch_field(&card, next_is_continue)?;
    let mut raw = vec![card];
    if continues {
        while *i + 1 < cards.len() {
            let next = cards[*i + 1];
            if !is_continue(&next) {
                break;
            }
            let (piece, next_comment, next_continues) =
                parse_string_field(String::from_utf8_lossy(&next[10..]).trim_start());
            append_continued_piece(&mut value, &piece);
            if next_comment.is_some() {
                comment = next_comment;
            }
            raw.push(next);
            *i += 1;
            if !next_continues {
                break;
            }
        }
    }
    trim_string_value(&mut value);
    Some(crate::record::Record::from_raw(
        RecordKind::Hierarch {
            keyword,
            value,
            comment,
        },
        raw,
    ))
}

/// Drop the `&` continuation marker from a string value and append the next card's piece.
fn append_continued_piece(value: &mut Value, piece: &str) {
    if let Value::Str(content) = value {
        content.pop();
        content.push_str(piece);
    }
}

/// Trim trailing padding from a string value.
fn trim_string_value(value: &mut Value) {
    if let Value::Str(content) = value {
        content.truncate(content.trim_end().len());
    }
}

fn parse_hierarch_field(
    card: &[u8; CARD_LEN],
    next_is_continue: bool,
) -> Option<(String, (Value, Option<String>), bool)> {
    let text = std::str::from_utf8(card).ok()?;
    let rest = text.strip_prefix("HIERARCH").map(str::trim_start)?;
    let (keyword, field) = rest.split_once('=')?;
    let keyword = keyword.split_whitespace().collect::<Vec<_>>().join(" ");
    crate::record::validate_hierarch_keyword(&keyword).ok()?;
    let field = field.trim_start();
    if field.starts_with('\'') {
        let (content, comment, continued) = parse_string_field(field);
        Some((
            keyword,
            (Value::Str(content), comment),
            continued && next_is_continue,
        ))
    } else {
        let (token, comment) = split_comment(field);
        Some((
            keyword,
            (Value::Literal(token.trim().to_string()), comment),
            false,
        ))
    }
}

/// Parse a quoted string field: return the unescaped content (trailing `&` continuation marker
/// removed), any inline comment, and whether the value continues.
fn parse_string_field(field: &str) -> (String, Option<String>, bool) {
    let rest = match field.strip_prefix('\'') {
        Some(r) => r,
        None => return (String::new(), None, false),
    };
    let chars: Vec<char> = rest.chars().collect();
    let mut content = String::new();
    let mut k = 0;
    while k < chars.len() {
        if chars[k] == '\'' {
            if chars.get(k + 1) == Some(&'\'') {
                content.push('\'');
                k += 2;
                continue;
            }
            k += 1;
            break;
        }
        content.push(chars[k]);
        k += 1;
    }
    let remainder: String = chars[k..].iter().collect();
    let comment = extract_comment(&remainder);
    // `content` keeps a trailing '&'; the caller drops it only when a CONTINUE card follows.
    let cont = content.ends_with('&');
    (content, comment, cont)
}

/// A comment after a value: text following the first `/`.
fn extract_comment(s: &str) -> Option<String> {
    let idx = s.find('/')?;
    let c = s[idx + 1..].trim().to_string();
    (!c.is_empty()).then_some(c)
}

/// Split a literal field into its token and optional comment.
fn split_comment(s: &str) -> (&str, Option<String>) {
    match s.find('/') {
        Some(idx) => (&s[..idx], extract_comment(&s[idx..])),
        None => (s, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn block(cards: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        for c in cards {
            let mut b = c.as_bytes().to_vec();
            b.resize(CARD_LEN, b' ');
            out.extend(b);
        }
        let mut end = b"END".to_vec();
        end.resize(CARD_LEN, b' ');
        out.extend(end);
        out
    }

    #[test]
    fn hierarch_trailing_ampersand_is_continuation_only_before_continue() {
        let no_continue = block(&["HIERARCH ESO OBS NAME = 'abc&'"]);
        let header = parse_header(&no_continue).unwrap();
        assert_eq!(
            header
                .get_str(crate::Key::hierarch("ESO OBS NAME"))
                .unwrap(),
            Some("abc&")
        );

        let with_continue = block(&["HIERARCH ESO OBS NAME = 'abc&'", "CONTINUE  'def'"]);
        let header = parse_header(&with_continue).unwrap();
        assert_eq!(
            header
                .get_str(crate::Key::hierarch("ESO OBS NAME"))
                .unwrap(),
            Some("abcdef")
        );
        assert_eq!(
            header.cards().len(),
            1,
            "the CONTINUE card folds into the HIERARCH record"
        );
        assert_eq!(&header.to_header_bytes()[..160], &with_continue[..160]);
    }

    #[test]
    fn fully_blank_card_is_opaque_blank_with_text_is_commentary() {
        let h = parse_header(&block(&["", "        some annotation"])).unwrap();
        assert!(matches!(
            h.cards()[0].kind,
            RecordKind::Opaque { ref text } if text.is_empty()
        ));
        assert!(matches!(
            h.cards()[1].kind,
            RecordKind::Commentary { ref keyword, ref text }
                if keyword.is_empty() && text == "some annotation"
        ));
    }

    #[test]
    fn stray_continue_is_opaque() {
        // CONTINUE without a preceding '&'-terminated string is not a value card.
        let h = parse_header(&block(&["OBJECT  = 'X'", "CONTINUE  'orphan'"])).unwrap();
        assert_eq!(h.get_str("OBJECT").unwrap(), Some("X"));
        assert!(matches!(h.cards()[1].kind, RecordKind::Opaque { .. }));
    }

    #[test]
    fn hierarch_continue_run_spans_cards_and_takes_the_last_comment() {
        let bytes = block(&[
            "HIERARCH ESO OBS NAME = 'aaa&' / first",
            "CONTINUE  'bbb&' / middle",
            "CONTINUE  'ccc  ' / tail note",
            "CONTINUE  'orphan'",
        ]);
        let h = parse_header(&bytes).unwrap();
        assert_eq!(
            h.get_str(crate::Key::hierarch("ESO OBS NAME")).unwrap(),
            Some("aaabbbccc")
        );
        assert_eq!(h.cards()[0].comment(), Some("tail note"));
        assert_eq!(h.cards().len(), 2, "the run ends where '&' stops");
        assert!(matches!(h.cards()[1].kind, RecordKind::Opaque { .. }));
        assert_eq!(&h.to_header_bytes()[..320], &bytes[..320]);
    }

    #[test]
    fn continue_comment_comes_from_last_card() {
        let h = parse_header(&block(&["LONG    = 'aaa&'", "CONTINUE  'bbb' / tail note"])).unwrap();
        assert_eq!(h.get_str("LONG").unwrap(), Some("aaabbb"));
        assert_eq!(h.cards()[0].comment(), Some("tail note"));
    }

    #[test]
    fn continue_run_at_end_of_input_keeps_marker() {
        // '&' with no following CONTINUE card: marker is literal content.
        let h = parse_header(&block(&["LONG    = 'aaa&'"])).unwrap();
        assert_eq!(h.get_str("LONG").unwrap(), Some("aaa&"));
    }

    #[test]
    fn trailing_partial_card_is_dropped() {
        let mut bytes = block(&["OBJECT  = 'X'"]);
        bytes.extend_from_slice(b"GAIN    = 1"); // 11 bytes, not a full card
        let h = parse_header(&bytes).unwrap();
        assert_eq!(h.get_str("OBJECT").unwrap(), Some("X"));
        assert_eq!(h.count("GAIN"), 0);
    }

    #[test]
    fn non_utf8_bytes_parse_lossily() {
        let mut cards = block(&["OBJECT  = 'X'"]);
        cards[15] = 0xff; // inside the value field
        let h = parse_header(&cards).unwrap();
        assert_eq!(h.cards().len(), 1, "card is retained, lossily decoded");
    }

    /// Build a header block from raw card bytes, space-padded to 80 and closed with `END`.
    fn raw_block(cards: &[&[u8]]) -> Vec<u8> {
        let mut out = Vec::new();
        for c in cards {
            let mut b = c.to_vec();
            b.resize(CARD_LEN, b' ');
            out.extend(b);
        }
        let mut end = b"END".to_vec();
        end.resize(CARD_LEN, b' ');
        out.extend(end);
        out
    }

    // A card is 80 raw bytes at fixed offsets, but lossy decoding expands each invalid byte to a
    // 3-byte U+FFFD, so string offsets drift out of step with card offsets. Each case below put a
    // decoded character across a slice boundary and panicked in 0.4.2. The property below only
    // compares retained bytes, so these pin the decoded text and the logical record count.

    #[test]
    fn keyword_offset_inside_replacement_char() {
        // 0xff at byte 6 decodes to U+FFFD spanning string offsets 6..9, so offset 8 is interior.
        let h = parse_header(&raw_block(&[b"OBJECT\xffT= 'X'"])).unwrap();
        assert_eq!(h.cards().len(), 1);
    }

    #[test]
    fn keyword_offset_inside_multibyte_utf8() {
        // Valid UTF-8, not a decoding artefact: 'é' occupies bytes 7..9.
        let h = parse_header(&raw_block(&[b"OBJECT \xc3\xa9= 'X'"])).unwrap();
        assert_eq!(h.cards().len(), 1);
    }

    #[test]
    fn value_field_offset_inside_replacement_char() {
        // Two invalid bytes leave offset 8 on a boundary but put offset 10 inside a U+FFFD.
        let h = parse_header(&raw_block(&[b"OBJEC\xff\xff = 'X'"])).unwrap();
        assert_eq!(h.cards().len(), 1);
    }

    #[test]
    fn continue_field_offset_inside_replacement_char() {
        // The "CONTINUE" check constrains bytes 0..8 only; byte 8 still shifts offset 10.
        let h = parse_header(&raw_block(&[b"LONG    = 'aaa&'", b"CONTINUE\xff 'bbb'"])).unwrap();
        assert_eq!(
            h.cards().len(),
            1,
            "the CONTINUE card folds into the value record"
        );
    }

    #[test]
    fn commentary_and_blank_keyword_text_decodes_lossily() {
        let h = parse_header(&raw_block(&[b"COMMENT \xff note", b"        \xff note"])).unwrap();
        assert_eq!(h.cards().len(), 2);
        assert!(matches!(
            h.cards()[0].kind,
            RecordKind::Commentary { ref text, .. } if text.contains('\u{fffd}')
        ));
        assert!(matches!(
            h.cards()[1].kind,
            RecordKind::Commentary { ref text, .. } if text.contains('\u{fffd}')
        ));
    }

    #[test]
    fn input_shorter_than_one_card_yields_no_cards() {
        // `chunks_exact` drops a partial card, so truncated input never reaches a field offset.
        assert_eq!(Header::parse(b"OBJECT\xff").unwrap().cards().len(), 0);
        assert_eq!(Header::parse(b"").unwrap().cards().len(), 0);
    }

    /// 80-byte cards that reach every parse branch: a mix of keywords, `= ` value indicators, quotes,
    /// `&`, `/`, and invalid UTF-8 bytes. A decoded character can straddle a field offset, which
    /// panicked in 0.4.2 (slicing a lossily decoded string at byte offsets 8 and 10).
    /// 32 cases with a pinned RNG seed, so every PR run replays the same inputs. Set
    /// `FITS_HEADER_RANDOM_SEED` (any value) for stress runs to draw a random seed instead; a
    /// `PROPTEST_RNG_SEED` from the environment still wins.
    fn pinned(cases: u32) -> ProptestConfig {
        let mut config = ProptestConfig::with_cases(cases);
        if matches!(config.rng_seed, proptest::test_runner::RngSeed::Random)
            && std::env::var_os("FITS_HEADER_RANDOM_SEED").is_none()
        {
            config.rng_seed = proptest::test_runner::RngSeed::Fixed(0x5EED_F175);
        }
        config
    }

    fn card_strategy() -> impl Strategy<Value = Vec<u8>> {
        const ALPHABET: &[u8] = b"'&/= TF01.ABC\xff\xc3\xa9";
        let keyword = prop_oneof![
            Just(b"OBJECT  ".to_vec()),
            Just(b"CONTINUE".to_vec()),
            Just(b"HIERARCH".to_vec()),
            Just(b"COMMENT ".to_vec()),
            Just(b"        ".to_vec()),
            prop::collection::vec(any::<u8>(), 8),
        ];
        let indicator = prop_oneof![
            Just(b"= ".to_vec()),
            Just(b"  ".to_vec()),
            prop::collection::vec(prop::sample::select(ALPHABET), 2),
        ];
        let field = prop::collection::vec(prop::sample::select(ALPHABET), 70);
        (keyword, indicator, field).prop_map(|(mut k, i, f)| {
            k.extend(i);
            k.extend(f);
            k
        })
    }

    fn is_end(card: &[u8]) -> bool {
        String::from_utf8_lossy(&card[..8]).trim() == "END"
    }

    proptest! {
        #![proptest_config(pinned(32))]

        /// Invariant: any 80-byte-aligned input parses without panic, and every card before `END`
        /// (a partial trailing card is dropped) is retained verbatim and re-serializes unchanged.
        #[test]
        fn arbitrary_cards_parse_and_reserialize_verbatim(
            cards in prop::collection::vec(card_strategy(), 0..6),
            partial in prop::collection::vec(any::<u8>(), 0..CARD_LEN),
        ) {
            let mut input: Vec<u8> = cards.concat();
            input.extend(&partial);
            let kept: Vec<u8> = cards.iter().take_while(|c| !is_end(c)).flatten().copied().collect();

            let header = Header::parse(&input).unwrap();
            let out = header.to_header_bytes();
            prop_assert_eq!(&out[..kept.len()], &kept[..]);
            prop_assert_eq!(Header::parse(&out).unwrap(), header);
        }

        /// Invariant: arbitrary bytes of any length never panic the parser.
        #[test]
        fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
            prop_assert!(Header::parse(&bytes).is_ok());
        }
    }

    #[test]
    fn value_needs_equals_space() {
        // '=' not followed by a space is not a value indicator.
        let h = parse_header(&block(&["WEIRD   =X"])).unwrap();
        assert!(matches!(h.cards()[0].kind, RecordKind::Opaque { .. }));
    }
}
