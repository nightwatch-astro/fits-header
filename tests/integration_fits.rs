// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! One realistic, standards-valid FITS file (sized primary HDU with a data array) read from
//! disk and edited in place. Byte-exactness cases (no-op, shrink, later HDUs, symlinks) live in
//! `update_file.rs`.

mod common;
use common::{build, TempFile};
use fits_header::{Header, Key, BLOCK_LEN};
use std::fs;

const NAXIS1: usize = 15;
const NAXIS2: usize = 15;

/// A realistic primary header, with 40 `HISTORY` cards so it spans two blocks.
fn realistic_header_block() -> Vec<u8> {
    let mut cards: Vec<String> = vec![
        "SIMPLE  =                    T / conforms to FITS standard".to_string(),
        "BITPIX  =                    8 / unsigned 8-bit integer".to_string(),
        "NAXIS   =                    2 / number of data axes".to_string(),
        format!("NAXIS1  = {NAXIS1:>20} / axis 1 length"),
        format!("NAXIS2  = {NAXIS2:>20} / axis 2 length"),
        "OBJECT  = 'M31     ' / target name".to_string(),
        "DATE-OBS= '2026-07-11T22:15:03' / UTC start of exposure".to_string(),
        "EXPTIME =                120.0 / exposure time in seconds".to_string(),
        "HIERARCH ESO DET DIT =               10.0 / integration time".to_string(),
        "COMMENT calibration frame".to_string(),
    ];
    cards.extend((0..40).map(|i| format!("HISTORY filler card {i}")));
    let refs: Vec<&str> = cards.iter().map(String::as_str).collect();
    build(&refs)
}

#[test]
fn realistic_file_reads_and_edits_without_touching_the_data_unit() {
    let header = realistic_header_block();
    assert_eq!(header.len(), 2 * BLOCK_LEN, "fixture spans two blocks");
    // The data unit is the 225 pixel bytes zero-padded to a whole 2880-byte block.
    let mut data: Vec<u8> = (0..NAXIS1 * NAXIS2).map(|i| (i % 256) as u8).collect();
    data.resize(BLOCK_LEN, 0);
    let mut file = header.clone();
    file.extend_from_slice(&data);
    let f = TempFile::with_bytes("integration", &file);

    let h = Header::read_from_file(&f.0).unwrap();
    assert_eq!(h.get_str("OBJECT").unwrap(), Some("M31"));
    assert_eq!(h.get_str("DATE-OBS").unwrap(), Some("2026-07-11T22:15:03"));
    assert_eq!(h.get::<f64>("EXPTIME").unwrap(), Some(120.0));
    assert_eq!(h.get::<i64>("NAXIS1").unwrap(), Some(NAXIS1 as i64));
    assert_eq!(h.get_all::<String>("HISTORY").len(), 40);
    assert_eq!(
        h.get::<f64>(Key::hierarch("ESO DET DIT")).unwrap(),
        Some(10.0)
    );

    // An edit that grows the header across a block boundary.
    Header::update_file(&f.0, |h| {
        h.set("OBJECT", "NGC 7000")?;
        for i in 0..40 {
            h.append("HISTORY", format!("growth card {i}"))?;
        }
        Ok(())
    })
    .unwrap();

    let after = fs::read(&f.0).unwrap();
    let new_header_len = after.len() - data.len();
    assert_eq!(new_header_len, 3 * BLOCK_LEN, "grew by one whole block");
    assert_eq!(
        &after[new_header_len..],
        &data[..],
        "padded data block preserved"
    );
    let reread = Header::parse(&after[..new_header_len]).unwrap();
    assert_eq!(reread.get_str("OBJECT").unwrap(), Some("NGC 7000"));
    assert_eq!(reread.get_all::<String>("HISTORY").len(), 80);
}
