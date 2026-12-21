// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Hot paths: parse a realistic header, serialize it untouched and edited, and apply a keyword batch.

use divan::black_box;
use fits_header::{Header, Key};

fn main() {
    divan::main();
}

/// A header like a camera frame: mandatory cards, observation metadata, a long `HISTORY` log, a
/// `HIERARCH` card and a CONTINUE-split string, padded to whole 2880-byte blocks.
fn realistic_header_bytes() -> Vec<u8> {
    let mut h = Header::new();
    h.set("SIMPLE", true).unwrap();
    h.set("BITPIX", 16).unwrap();
    h.set("NAXIS", 2).unwrap();
    h.set("NAXIS1", 4144).unwrap();
    h.set("NAXIS2", 2822).unwrap();
    h.set("OBJECT", "M31").unwrap();
    h.set("DATE-OBS", "2026-07-11T22:15:03.250").unwrap();
    h.set("EXPTIME", 120.0).unwrap();
    h.set("GAIN", 120).unwrap();
    h.set("CCD-TEMP", -10.1).unwrap();
    h.set("FILTER", "Ha").unwrap();
    h.set("INSTRUME", "ZWO ASI294MC Pro").unwrap();
    h.set("RA", 10.684_708_3).unwrap();
    h.set("DEC", 41.268_75).unwrap();
    h.set(Key::hierarch("ESO DET DIT"), 10.0).unwrap();
    h.set("NOTES", "n".repeat(200).as_str()).unwrap();
    for i in 0..60 {
        h.append("HISTORY", format!("calibration step {i}: dark, flat, bias"))
            .unwrap();
    }
    h.to_header_bytes()
}

#[divan::bench]
fn parse(bencher: divan::Bencher) {
    let bytes = realistic_header_bytes();
    bencher.bench(|| Header::parse(black_box(&bytes)).unwrap());
}

#[divan::bench]
fn write_untouched(bencher: divan::Bencher) {
    let header = Header::parse(&realistic_header_bytes()).unwrap();
    bencher.bench(|| black_box(&header).to_header_bytes());
}

#[divan::bench]
fn write_after_edit(bencher: divan::Bencher) {
    let mut header = Header::parse(&realistic_header_bytes()).unwrap();
    header.set("EXPTIME", 300.0).unwrap();
    header.set("NOTES", "m".repeat(300).as_str()).unwrap();
    bencher.bench(|| black_box(&header).to_header_bytes());
}

#[divan::bench]
fn get_typed_values(bencher: divan::Bencher) {
    let header = Header::parse(&realistic_header_bytes()).unwrap();
    bencher.bench(|| {
        let h = black_box(&header);
        (
            h.get::<f64>("EXPTIME").unwrap(),
            h.get::<i64>("GAIN").unwrap(),
            h.get_str("OBJECT").unwrap(),
            h.get::<time::PrimitiveDateTime>("DATE-OBS").unwrap(),
        )
    });
}

#[divan::bench]
fn set_many_batch(bencher: divan::Bencher) {
    let header = Header::parse(&realistic_header_bytes()).unwrap();
    bencher
        .with_inputs(|| header.clone())
        .bench_local_values(|mut h| {
            h.set_many([("EXPTIME", 60.0), ("CCD-TEMP", -15.0), ("RA", 11.0)])
                .unwrap();
            h
        });
}
