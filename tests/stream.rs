// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `Header::read_from`, `header_len` and `Header::copy_with_edit`: bounded, reader-based
//! header access and the single `END` rule.

mod common;
use common::{build, card};
use fits_header::{header_len, FitsError, Header, BLOCK_LEN, CARD_LEN};
use std::io::{self, Read, Write};

const SIMPLE: &str = "SIMPLE  =                    T";

/// `n` filler cards then `END`, padded to whole blocks.
fn filler(n: usize) -> Vec<u8> {
    let cards: Vec<String> = (0..n).map(|i| format!("COMMENT {i}")).collect();
    let refs: Vec<&str> = cards.iter().map(String::as_str).collect();
    build(&refs)
}

#[test]
fn read_from_returns_header_and_length_and_leaves_reader_at_data() {
    let mut bytes = build(&[SIMPLE, "OBJECT  = 'M31     '"]);
    bytes.extend_from_slice(b"pixels");
    let mut reader = &bytes[..];
    let (header, len) = Header::read_from(&mut reader, 4).unwrap();
    assert_eq!(len, BLOCK_LEN);
    assert_eq!(header.get_str("OBJECT").unwrap(), Some("M31"));
    assert_eq!(reader, b"pixels", "the data unit is untouched");
}

#[test]
fn read_from_matches_parse_on_a_multi_block_header() {
    let mut bytes = filler(40); // 41 cards: END lands in block 2
    assert_eq!(bytes.len(), 2 * BLOCK_LEN);
    bytes.extend_from_slice(b"pixels");
    let (header, len) = Header::read_from(&bytes[..], 2).unwrap();
    assert_eq!(len, 2 * BLOCK_LEN);
    assert_eq!(header, Header::parse(&bytes[..len]).unwrap());
    assert_eq!(header_len(&bytes).unwrap(), len);
}

#[test]
fn the_cap_is_a_parameter_and_exceeding_it_is_a_clear_error() {
    let bytes = filler(40);
    assert!(Header::read_from(&bytes[..], 2).is_ok());
    let err = Header::read_from(&bytes[..], 1).unwrap_err();
    assert_eq!(err, FitsError::HeaderTooLong { max_blocks: 1 });
    assert_eq!(
        err.to_string(),
        "no END card within the first 1 header blocks"
    );
    assert_eq!(
        Header::read_from(&bytes[..], 0).unwrap_err(),
        FitsError::HeaderTooLong { max_blocks: 0 }
    );
}

#[test]
fn the_cap_bounds_how_much_is_read() {
    /// Counts bytes handed out and never ends: END is never found.
    struct Endless(usize);
    impl Read for Endless {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            buf.fill(b' ');
            self.0 += buf.len();
            Ok(buf.len())
        }
    }
    let mut reader = Endless(0);
    assert_eq!(
        Header::read_from(&mut reader, 3).unwrap_err(),
        FitsError::HeaderTooLong { max_blocks: 3 }
    );
    assert_eq!(reader.0, 3 * BLOCK_LEN);
}

#[test]
fn eof_before_end_is_missing_end_and_eof_inside_the_end_block_is_truncated() {
    let no_end: Vec<u8> = (0..36).flat_map(|_| card("COMMENT x")).collect();
    assert_eq!(
        Header::read_from(&no_end[..], 4).unwrap_err(),
        FitsError::MissingEnd
    );
    assert_eq!(header_len(&no_end).unwrap_err(), FitsError::MissingEnd);
    assert_eq!(
        Header::read_from(&b""[..], 4).unwrap_err(),
        FitsError::MissingEnd
    );

    let full = build(&[SIMPLE]);
    let cut = &full[..CARD_LEN * 3];
    assert_eq!(
        Header::read_from(cut, 4).unwrap_err(),
        FitsError::TruncatedHeader
    );
    assert_eq!(header_len(cut).unwrap_err(), FitsError::TruncatedHeader);
}

#[test]
fn a_reader_that_returns_short_reads_is_assembled() {
    struct OneByte<'a>(&'a [u8]);
    impl Read for OneByte<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.0.len().min(1).min(buf.len());
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }
    let bytes = build(&[SIMPLE, "OBJECT  = 'M31     '"]);
    let (header, len) = Header::read_from(OneByte(&bytes), 1).unwrap();
    assert_eq!(len, BLOCK_LEN);
    assert_eq!(header.get_str("OBJECT").unwrap(), Some("M31"));
}

#[test]
fn a_reader_error_is_an_io_error() {
    struct Failing;
    impl Read for Failing {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("boom"))
        }
    }
    assert!(matches!(
        Header::read_from(Failing, 1),
        Err(FitsError::Io(m)) if m.contains("boom")
    ));
}

/// One END rule. Pinned decisions: the first 8 bytes trimmed of whitespace; bytes 9-80 are
/// ignored; lowercase and NUL padding are not END.
#[test]
fn end_rule_is_the_first_eight_bytes_trimmed() {
    let block = |end: &[u8]| {
        let mut b = card("SIMPLE  =                    T");
        let mut e = end.to_vec();
        e.resize(CARD_LEN, b' ');
        b.extend(e);
        b.resize(BLOCK_LEN, b' ');
        b
    };
    // END then spaces: the standard form.
    assert_eq!(header_len(&block(b"END")).unwrap(), BLOCK_LEN);
    // Trailing text after column 8 is ignored.
    assert_eq!(header_len(&block(b"END     trailing")).unwrap(), BLOCK_LEN);
    // Lowercase is not END: the header has none.
    assert_eq!(
        header_len(&block(b"end")).unwrap_err(),
        FitsError::MissingEnd
    );
    // NUL is not whitespace: END+NUL is not END.
    assert_eq!(
        header_len(&block(b"END\0\0\0\0\0")).unwrap_err(),
        FitsError::MissingEnd
    );
    // A keyword that merely starts with END is not END.
    assert_eq!(
        header_len(&block(b"ENDX")).unwrap_err(),
        FitsError::MissingEnd
    );
}

#[test]
fn every_end_rule_consumer_agrees() {
    // parse stops at the same card header_len and read_from stop at.
    for end in [&b"END"[..], b"END     junk", b" END"] {
        let mut bytes = card("OBJECT  = 'A'");
        let mut e = end.to_vec();
        e.resize(CARD_LEN, b' ');
        bytes.extend(e);
        bytes.extend(card("OBJECT  = 'B'")); // after END: ignored
        bytes.resize(BLOCK_LEN, b' ');
        let (header, len) = Header::read_from(&bytes[..], 1).unwrap();
        assert_eq!(len, header_len(&bytes).unwrap());
        assert_eq!(header, Header::parse(&bytes).unwrap());
        assert_eq!(header.count("OBJECT"), 1);
    }
}

#[test]
fn copy_with_edit_edits_the_header_and_streams_the_rest() {
    let header = build(&[SIMPLE, "OBJECT  = 'M31     '"]);
    let data: Vec<u8> = (0..=255u8).cycle().take(3 * BLOCK_LEN + 7).collect();
    let mut src = header.clone();
    src.extend_from_slice(&data);

    let mut out = Vec::new();
    let written = Header::copy_with_edit(&src[..], &mut out, |h| {
        h.set("OBJECT", "NGC 7000")?;
        Ok(())
    })
    .unwrap();
    assert_eq!(written as usize, out.len());
    assert_eq!(out.len(), BLOCK_LEN + data.len());
    assert_eq!(&out[BLOCK_LEN..], &data[..], "data unit byte-identical");
    assert_eq!(
        Header::parse(&out).unwrap().get_str("OBJECT").unwrap(),
        Some("NGC 7000")
    );
}

#[test]
fn copy_with_edit_noop_is_byte_identical() {
    let mut src = build(&[SIMPLE, "OBJECT  = 'M31     '"]);
    src.extend_from_slice(b"tail");
    let mut out = Vec::new();
    Header::copy_with_edit(&src[..], &mut out, |_| Ok(())).unwrap();
    assert_eq!(out, src);
}

#[test]
fn copy_with_edit_grows_the_header_by_a_block_when_needed() {
    let mut src = filler(35); // 35 cards + END: block 1 is full
    assert_eq!(src.len(), BLOCK_LEN);
    src.extend_from_slice(b"tail");
    let mut out = Vec::new();
    Header::copy_with_edit(&src[..], &mut out, |h| {
        h.set("OBJECT", "NGC 7000")?;
        Ok(())
    })
    .unwrap();
    assert_eq!(out.len(), 2 * BLOCK_LEN + 4);
    assert_eq!(&out[2 * BLOCK_LEN..], b"tail");
}

#[test]
fn copy_with_edit_does_not_hold_the_file_in_memory() {
    // 64 MiB of data unit behind a one-block header; the writer discards it.
    struct Counting(u64);
    impl Write for Counting {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0 += buf.len() as u64;
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let header = build(&[SIMPLE]);
    let data_len = 64usize << 20;
    let reader = (&header[..]).chain(io::repeat(7).take(data_len as u64));
    let mut sink = Counting(0);
    let written = Header::copy_with_edit(reader, &mut sink, |_| Ok(())).unwrap();
    assert_eq!(written, (BLOCK_LEN + data_len) as u64);
    assert_eq!(sink.0, written);
}

#[test]
fn copy_with_edit_writes_nothing_when_the_edit_fails() {
    let src = build(&[SIMPLE]);
    let mut out = Vec::new();
    let err = Header::copy_with_edit(&src[..], &mut out, |h| h.set("TOOLONGKEY", 1)).unwrap_err();
    assert!(matches!(err, FitsError::KeywordTooLong { .. }));
    assert!(out.is_empty());
}

#[test]
fn copy_with_edit_writes_nothing_without_an_end_card() {
    let src: Vec<u8> = (0..36).flat_map(|_| card("COMMENT x")).collect();
    let mut out = Vec::new();
    let err = Header::copy_with_edit(&src[..], &mut out, |_| Ok(())).unwrap_err();
    assert_eq!(err, FitsError::MissingEnd);
    assert!(out.is_empty());
}

#[test]
fn copy_with_edit_surfaces_a_write_failure() {
    struct Full;
    impl Write for Full {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("disk full"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let src = build(&[SIMPLE]);
    assert!(matches!(
        Header::copy_with_edit(&src[..], Full, |_| Ok(())),
        Err(FitsError::Io(m)) if m.contains("disk full")
    ));
}
