// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! `Header::update_file` byte-exactness: editing a file's header never disturbs the data
//! unit or anything after it.

mod common;
use common::{build, card, TempFile};
use fits_header::Header;
use std::fs;
use std::path::Path;

fn write_fixture(name: &str, header: &[u8], data: &[u8]) -> TempFile {
    let mut bytes = header.to_vec();
    bytes.extend_from_slice(data);
    TempFile::with_bytes(name, &bytes)
}

#[test]
fn noop_update_reproduces_file_byte_for_byte() {
    let header = build(&["OBJECT  = 'M31     '", "EXPTIME = 120.0"]);
    let data: Vec<u8> = (0u8..=255).collect();
    let mut original = header.clone();
    original.extend_from_slice(&data);

    let f = write_fixture("noop", &header, &data);
    Header::update_file(&f.0, |_h| Ok(())).unwrap();

    assert_eq!(fs::read(&f.0).unwrap(), original);
}

#[test]
fn edit_changes_header_preserves_data_tail() {
    let header = build(&["OBJECT  = 'M31     '", "EXPTIME = 120.0"]);
    let data: Vec<u8> = (0u8..=255).collect();

    let f = write_fixture("edit", &header, &data);
    Header::update_file(&f.0, |h| {
        h.set("OBJECT", "NGC 7000")?;
        Ok(())
    })
    .unwrap();

    let after = fs::read(&f.0).unwrap();
    // No card was added/removed, so the header block size is unchanged.
    assert_eq!(after.len(), header.len() + data.len());
    assert_ne!(&after[..header.len()], &header[..], "header block changed");
    assert_eq!(
        &after[header.len()..],
        &data[..],
        "data tail preserved byte-for-byte"
    );

    let h = Header::parse(&after[..header.len()]).unwrap();
    assert_eq!(h.get_str("OBJECT").unwrap(), Some("NGC 7000"));
}

#[test]
fn edit_crossing_block_boundary_grows_by_one_block_preserves_tail() {
    let header = build(&["OBJECT  = 'M31     '"]);
    assert_eq!(header.len(), 2880, "fixture fits in a single block");
    let data = vec![0x42u8; 50];

    let f = write_fixture("boundary", &header, &data);
    Header::update_file(&f.0, |h| {
        for i in 0..40 {
            h.append("HISTORY", format!("step {i}"))?;
        }
        Ok(())
    })
    .unwrap();

    let after = fs::read(&f.0).unwrap();
    // 1 OBJECT + 40 HISTORY + END = 42 cards * 80 = 3360 bytes -> 2 blocks (5760 bytes).
    let new_header_len = 5760;
    assert_eq!(after.len(), new_header_len + data.len());
    assert_eq!(
        new_header_len,
        header.len() + 2880,
        "grew by exactly one block"
    );
    assert_eq!(
        &after[new_header_len..],
        &data[..],
        "data tail preserved across the boundary crossing"
    );

    let h = Header::parse(&after[..new_header_len]).unwrap();
    assert_eq!(h.get_all::<String>("HISTORY").len(), 40);
}

#[test]
fn second_hdu_after_data_unit_stays_intact() {
    let primary_header = build(&["SIMPLE  =                    T", "OBJECT  = 'M31     '"]);
    let primary_data = vec![0x11u8; 2880];
    let second_hdu = build(&["XTENSION= 'IMAGE   '", "OBJECT  = 'DARK    '"]);
    let second_data = vec![0x22u8; 100];

    let mut rest = primary_data.clone();
    rest.extend_from_slice(&second_hdu);
    rest.extend_from_slice(&second_data);

    let f = write_fixture("second-hdu", &primary_header, &rest);
    Header::update_file(&f.0, |h| {
        h.set("OBJECT", "M31-edited")?;
        Ok(())
    })
    .unwrap();

    let after = fs::read(&f.0).unwrap();
    // The edit didn't change the primary header's card count, so its block count is stable.
    assert_eq!(
        &after[primary_header.len()..],
        &rest[..],
        "data unit and second HDU untouched"
    );

    let h = Header::parse(&after[..primary_header.len()]).unwrap();
    assert_eq!(h.get_str("OBJECT").unwrap(), Some("M31-edited"));
}

#[test]
fn missing_end_card_errors() {
    let mut bytes = vec![b' '; 2880];
    bytes[..6].copy_from_slice(b"OBJECT");
    let f = write_fixture("missing-end", &bytes, &[]);
    assert!(matches!(
        Header::update_file(&f.0, |_h| Ok(())),
        Err(fits_header::FitsError::MissingEnd)
    ));
}

#[test]
fn end_not_padded_to_block_errors_without_panic() {
    // A valid card + END = 160 bytes, never padded to 2880. The header region rounds up to a
    // full block, which runs past the file; this must Err, not panic on an out-of-range slice.
    let mut bytes = card("OBJECT  = 'M31     '");
    bytes.extend(card("END"));
    assert_eq!(bytes.len(), 160);
    let f = write_fixture("unpadded-end", &bytes, &[]);
    assert!(matches!(
        Header::update_file(&f.0, |_h| Ok(())),
        Err(fits_header::FitsError::TruncatedHeader)
    ));
    // File is untouched by the failed edit.
    assert_eq!(fs::read(&f.0).unwrap(), bytes);
}

#[test]
fn shrink_dropping_a_whole_block_preserves_data_on_boundary() {
    // 40 cards + END = 41 cards -> 3280 bytes -> 2 blocks (5760).
    let mut cards: Vec<String> = (0..40).map(|i| format!("HISTORY line {i}")).collect();
    cards.insert(0, "OBJECT  = 'M31     '".to_string());
    let header = {
        let mut out = Vec::new();
        for c in &cards {
            out.extend(card(c));
        }
        out.extend(card("END"));
        while out.len() % 2880 != 0 {
            out.push(b' ');
        }
        out
    };
    assert_eq!(header.len(), 5760, "fixture spans two blocks");
    let data: Vec<u8> = (0u8..=255).collect();

    let f = write_fixture("shrink-block", &header, &data);
    Header::update_file(&f.0, |h| {
        let count = h.count("HISTORY");
        for _ in 0..count {
            h.remove(("HISTORY", 0))?;
        }
        Ok(())
    })
    .unwrap();

    let after = fs::read(&f.0).unwrap();
    let new_header_len = after.len() - data.len();
    // 1 OBJECT + END = 2 cards -> one block.
    assert_eq!(new_header_len, 2880, "header shrank to a single block");
    assert_eq!(
        new_header_len % 2880,
        0,
        "data re-lands on a block boundary"
    );
    assert_eq!(
        &after[new_header_len..],
        &data[..],
        "data preserved across the whole-block shrink"
    );
    let h = Header::parse(&after[..new_header_len]).unwrap();
    assert_eq!(h.count("HISTORY"), 0);
    assert_eq!(h.get_str("OBJECT").unwrap(), Some("M31"));
}

#[cfg(unix)]
#[test]
fn update_follows_symlink_and_preserves_mode() {
    use std::os::unix::fs::PermissionsExt;

    let header = build(&["OBJECT  = 'M31     '"]);
    let data = vec![0x55u8; 32];
    let f = write_fixture("symlink-target", &header, &data);
    fs::set_permissions(&f.0, fs::Permissions::from_mode(0o600)).unwrap();

    // A symlink beside the real file; editing through it must edit the target, not replace
    // the link with a plain file.
    let link = f.0.with_extension("link");
    let _ = fs::remove_file(&link);
    std::os::unix::fs::symlink(&f.0, &link).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }
    let _guard = Cleanup(link.clone());

    Header::update_file(&link, |h| {
        h.set("OBJECT", "NGC 7000")?;
        Ok(())
    })
    .unwrap();

    // The link is still a symlink pointing at the real file.
    assert!(fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    // The real file was edited in place and kept its 0600 mode.
    let target_meta = fs::metadata(&f.0).unwrap();
    assert_eq!(target_meta.permissions().mode() & 0o777, 0o600);
    let after = fs::read(&f.0).unwrap();
    assert_eq!(
        &after[after.len() - data.len()..],
        &data[..],
        "data preserved"
    );
    let h = Header::parse(&after[..after.len() - data.len()]).unwrap();
    assert_eq!(h.get_str("OBJECT").unwrap(), Some("NGC 7000"));
}

/// The sorted names in `dir`.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn edit_object(h: &mut Header) -> fits_header::Result<()> {
    h.set("OBJECT", "NGC 7000")?;
    Ok(())
}

/// Restores a directory's mode on drop so the temp directory can be deleted after a failed
/// assertion.
#[cfg(unix)]
struct RestoreMode(std::path::PathBuf);

#[cfg(unix)]
impl Drop for RestoreMode {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
    }
}

/// When the temp file cannot be created, the update errors, the original bytes stay as they
/// were and the directory holds no temp file. A read-only directory makes the temp file
/// impossible to create; the target file itself stays writable, so an implementation that fell
/// back to writing in place would change the original and fail this test.
#[cfg(unix)]
#[test]
fn temp_creation_failure_leaves_original_bytes_and_no_temp_file() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("target.fits");
    let mut original = build(&["OBJECT  = 'M31     '"]);
    original.extend_from_slice(&[0x33u8; 64]);
    fs::write(&path, &original).unwrap();

    let _restore = RestoreMode(dir.path().to_path_buf());
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
    let probe = dir.path().join("probe");
    if fs::File::create(&probe).is_ok() {
        // Root ignores directory permissions, so the failure cannot be provoked here.
        eprintln!("skipped: a read-only directory still accepts new files (running as root?)");
        fs::remove_file(&probe).unwrap();
        return;
    }

    let result = Header::update_file(&path, edit_object);

    assert!(matches!(result, Err(fits_header::FitsError::Io(_))));
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(
        names(dir.path()),
        ["target.fits"],
        "no temp file left behind"
    );
}

/// A failure at the replace step, after the temp file is written: `path` becomes a non-empty
/// directory while the edit runs, so the final rename over it fails on every OS. The update
/// errors and leaves no temp file, and the directory holds exactly what it held before.
#[test]
fn failed_rename_leaves_no_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("target.fits");
    let aside = dir.path().join("aside.fits");
    let mut original = build(&["OBJECT  = 'M31     '"]);
    original.extend_from_slice(&[0x33u8; 64]);
    fs::write(&path, &original).unwrap();

    let result = Header::update_file(&path, |h| {
        edit_object(h)?;
        fs::rename(&path, &aside).unwrap();
        fs::create_dir(&path).unwrap();
        fs::write(path.join("keep"), b"keep").unwrap();
        Ok(())
    });

    assert!(matches!(result, Err(fits_header::FitsError::Io(_))));
    assert_eq!(fs::read(&aside).unwrap(), original);
    assert_eq!(names(dir.path()), ["aside.fits", "target.fits"]);
    assert_eq!(names(&path), ["keep"]);
}

/// Windows: a handle that denies delete sharing blocks the rename at the replace step. The
/// update errors, the target keeps its bytes and the temp file is gone.
#[cfg(windows)]
#[test]
fn blocked_rename_leaves_original_bytes_and_no_temp_file() {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 1;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("target.fits");
    let mut original = build(&["OBJECT  = 'M31     '"]);
    original.extend_from_slice(&[0x33u8; 64]);
    fs::write(&path, &original).unwrap();

    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&path)
        .unwrap();
    let result = Header::update_file(&path, edit_object);
    drop(held);

    assert!(matches!(result, Err(fits_header::FitsError::Io(_))));
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(
        names(dir.path()),
        ["target.fits"],
        "no temp file left behind"
    );
}

/// The setuid and setgid bits of the target survive an update, as the base's write-then-chmod
/// order kept them.
#[cfg(unix)]
#[test]
fn update_keeps_setuid_and_setgid_bits() {
    use std::os::unix::fs::PermissionsExt;

    for mode in [0o2750, 0o4750] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("target.fits");
        fs::write(&path, build(&["OBJECT  = 'M31     '"])).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        let set = fs::metadata(&path).unwrap().permissions().mode() & 0o7777;
        if set != mode {
            eprintln!("skipped {mode:o}: the process cannot set it (it became {set:o})");
            continue;
        }

        Header::update_file(&path, edit_object).unwrap();

        let after = fs::metadata(&path).unwrap().permissions().mode() & 0o7777;
        assert_eq!(after, mode, "special bits survive the update");
    }
}
