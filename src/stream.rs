// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Reader-based, bounded header access: [`Header::read_from`], [`header_len`] and
//! [`Header::copy_with_edit`]. None of them holds the data unit in memory.

use crate::error::{FitsError, Result};
use crate::header::Header;
use crate::{BLOCK_LEN, CARD_LEN};
use std::io::{self, Read, Write};

/// The block cap [`Header::copy_with_edit`] applies: 4096 blocks, about 11.8 MB of header.
pub const DEFAULT_MAX_HEADER_BLOCKS: usize = 4096;

/// The one `END` rule, shared by [`header_len`], [`Header::read_from`] and the parser.
///
/// A card is `END` when its first 8 bytes, with surrounding whitespace trimmed, are exactly
/// `END`. Bytes 9 to 80 are not looked at. Matching is case-sensitive, so `end` is an
/// ordinary card. NUL is not whitespace, so `END` followed by NUL bytes is not `END`.
pub(crate) fn is_end_card(card: &[u8]) -> bool {
    card.len() >= 8 && String::from_utf8_lossy(&card[..8]).trim() == "END"
}

/// The length in bytes of the header at the start of `bytes`: every card up to and including
/// `END`, rounded up to whole 2880-byte blocks. `bytes[..len]` is exactly what
/// [`Header::parse`] needs, and the data unit starts at `len`.
///
/// `END` is the first card whose first 8 bytes, trimmed of whitespace, are `END` (see
/// [`Header::read_from`] for how lowercase and NUL are treated).
///
/// Errors with [`FitsError::MissingEnd`] when no card in `bytes` is `END`, and with
/// [`FitsError::TruncatedHeader`] when `END` is found but `bytes` ends before its block does.
///
/// # Examples
///
/// ```
/// use fits_header::{header_len, BLOCK_LEN};
///
/// let mut bytes = b"END".to_vec();
/// bytes.resize(BLOCK_LEN, b' ');
/// bytes.extend_from_slice(b"data");
/// assert_eq!(header_len(&bytes).unwrap(), BLOCK_LEN);
/// ```
pub fn header_len(bytes: &[u8]) -> Result<usize> {
    let index = bytes
        .as_chunks::<CARD_LEN>()
        .0
        .iter()
        .position(|card| is_end_card(card))
        .ok_or(FitsError::MissingEnd)?;
    let len = ((index + 1) * CARD_LEN).div_ceil(BLOCK_LEN) * BLOCK_LEN;
    if len > bytes.len() {
        return Err(FitsError::TruncatedHeader);
    }
    Ok(len)
}

/// Read into `buf` until it is full or the reader ends; returns the bytes read.
fn read_up_to<R: Read>(reader: &mut R, buf: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

impl Header {
    /// Read the primary header from `reader`, one 2880-byte block at a time, and return it with
    /// the header's length in bytes.
    ///
    /// Memory is bounded by `max_blocks` blocks: the data unit is never read. On success the
    /// reader sits at the first byte after the header (the length returned), so the data unit
    /// can be read or copied next.
    ///
    /// # The `END` rule
    ///
    /// The header ends at the first card whose first 8 bytes, trimmed of whitespace, are
    /// `END`; the remaining 72 bytes are ignored. This is the rule [`Header::parse`],
    /// [`Header::update_file`] and [`header_len`] use. Two consequences:
    ///
    /// - Matching is case-sensitive: a card `end` is an ordinary card, and a header holding
    ///   only that has no `END`.
    /// - NUL is not whitespace: `END` followed by NUL bytes is not `END`. Such a header yields
    ///   [`FitsError::MissingEnd`] (or [`FitsError::HeaderTooLong`] if the cap is hit first)
    ///   instead of a guess about where it stops.
    ///
    /// # Errors
    ///
    /// - [`FitsError::HeaderTooLong`] when `max_blocks` blocks hold no `END` (always, for
    ///   `max_blocks == 0`).
    /// - [`FitsError::MissingEnd`] when the reader ends before any `END`.
    /// - [`FitsError::TruncatedHeader`] when it ends inside the block holding `END`.
    /// - [`FitsError::Io`] when the reader fails.
    ///
    /// # Examples
    ///
    /// ```
    /// use fits_header::{Header, BLOCK_LEN};
    ///
    /// let mut bytes = Vec::new();
    /// for card in ["OBJECT  = 'M31     '", "END"] {
    ///     let mut c = card.as_bytes().to_vec();
    ///     c.resize(80, b' ');
    ///     bytes.extend(c);
    /// }
    /// bytes.resize(BLOCK_LEN, b' ');
    /// bytes.extend_from_slice(&[0u8; 16]); // stand-in pixel data
    ///
    /// let (header, len) = Header::read_from(&bytes[..], 64).unwrap();
    /// assert_eq!(header.get_str("OBJECT").unwrap(), Some("M31"));
    /// assert_eq!(len, BLOCK_LEN);
    /// ```
    pub fn read_from<R: Read>(mut reader: R, max_blocks: usize) -> Result<(Header, usize)> {
        let mut bytes: Vec<u8> = Vec::new();
        for _ in 0..max_blocks {
            let start = bytes.len();
            bytes.resize(start + BLOCK_LEN, 0);
            let got = read_up_to(&mut reader, &mut bytes[start..])?;
            bytes.truncate(start + got);
            let has_end = bytes[start..]
                .as_chunks::<CARD_LEN>()
                .0
                .iter()
                .any(|card| is_end_card(card));
            if got < BLOCK_LEN {
                return Err(if has_end {
                    FitsError::TruncatedHeader
                } else {
                    FitsError::MissingEnd
                });
            }
            if has_end {
                return Ok((Header::parse(&bytes)?, bytes.len()));
            }
        }
        Err(FitsError::HeaderTooLong { max_blocks })
    }

    /// Copy a FITS file from `reader` to `writer` with its primary header edited, without
    /// holding the file in memory.
    ///
    /// Reads the primary header (at most [`DEFAULT_MAX_HEADER_BLOCKS`] blocks), runs `edit` on
    /// it, writes the re-serialized header, then streams every byte after the original header
    /// (the data unit and any later HDUs) unchanged. Returns the number of bytes written.
    ///
    /// If `edit` or the header read fails, nothing is written. `writer` is not flushed. To hash
    /// or count what was read or written, wrap `reader` or `writer`.
    ///
    /// # Examples
    ///
    /// ```
    /// use fits_header::{Header, BLOCK_LEN};
    ///
    /// let mut src = b"OBJECT  = 'M31     '".to_vec();
    /// src.resize(80, b' ');
    /// let mut end = b"END".to_vec();
    /// end.resize(80, b' ');
    /// src.extend(end);
    /// src.resize(BLOCK_LEN, b' ');
    /// src.extend_from_slice(&[1, 2, 3, 4]); // stand-in pixel data
    ///
    /// let mut out = Vec::new();
    /// let written = Header::copy_with_edit(&src[..], &mut out, |h| {
    ///     h.set("OBJECT", "NGC 7000")?;
    ///     Ok(())
    /// })
    /// .unwrap();
    /// assert_eq!(written as usize, out.len());
    /// assert_eq!(Header::parse(&out).unwrap().get_str("OBJECT").unwrap(), Some("NGC 7000"));
    /// assert_eq!(&out[out.len() - 4..], &[1, 2, 3, 4]);
    /// ```
    pub fn copy_with_edit<R: Read, W: Write>(
        mut reader: R,
        mut writer: W,
        edit: impl FnOnce(&mut Header) -> Result<()>,
    ) -> Result<u64> {
        let (mut header, _) = Header::read_from(&mut reader, DEFAULT_MAX_HEADER_BLOCKS)?;
        edit(&mut header)?;
        let head = header.to_header_bytes();
        writer.write_all(&head)?;
        let rest = io::copy(&mut reader, &mut writer)?;
        Ok(head.len() as u64 + rest)
    }
}
