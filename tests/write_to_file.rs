// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `Header::write_to_file` — creates a new file (header block + caller data) and refuses
//! to touch a path that already exists.

mod common;
use common::{build, TempFile};
use fits_header::{FitsError, Header};
use std::fs;

#[test]
fn creates_new_file_with_header_and_data() {
    let mut header = Header::new();
    header.set("OBJECT", "M31").unwrap();
    let data: Vec<u8> = (0u8..=255).collect();

    let f = TempFile::new("basic");
    header.write_to_file(&f.0, &data).unwrap();

    let expected_header = build(&["OBJECT  = 'M31     '"]);
    let on_disk = fs::read(&f.0).unwrap();
    assert_eq!(
        on_disk.len(),
        expected_header.len() + data.len(),
        "header block plus data"
    );
    assert_eq!(&on_disk[..expected_header.len()], &expected_header[..]);
    assert_eq!(&on_disk[expected_header.len()..], &data[..]);

    let parsed = Header::parse(&on_disk).unwrap();
    assert_eq!(parsed.get_str("OBJECT").unwrap(), Some("M31"));
}

#[test]
fn header_only_write_uses_empty_data() {
    let mut header = Header::new();
    header.set("OBJECT", "M31").unwrap();

    let f = TempFile::new("header-only");
    header.write_to_file(&f.0, &[]).unwrap();

    let expected_header = build(&["OBJECT  = 'M31     '"]);
    let on_disk = fs::read(&f.0).unwrap();
    assert_eq!(on_disk, expected_header, "just the padded header block");
}

#[test]
fn errors_and_does_not_modify_an_existing_path() {
    let original = b"not a fits file, left untouched".to_vec();
    let f = TempFile::with_bytes("existing", &original);

    let mut header = Header::new();
    header.set("OBJECT", "NGC 7000").unwrap();
    let result = header.write_to_file(&f.0, &[1, 2, 3]);

    assert!(
        matches!(result, Err(FitsError::Io(_))),
        "expected an I/O error, got {result:?}"
    );
    assert_eq!(
        fs::read(&f.0).unwrap(),
        original,
        "existing file's contents must survive the failed write"
    );
}
