mod common;

use common::{
    decode_with_image_crate, decode_with_jpegblocks, difference, encode_esp32_like, test_image,
};
use jpegblocks::BlockDecoder;

#[test]
fn reports_image_geometry() {
    let jpeg = encode_esp32_like(&test_image(48, 24), 90);

    let decoder = BlockDecoder::new(&jpeg).unwrap();

    assert_eq!((decoder.width(), decoder.height()), (48, 24));
    assert_eq!((decoder.blocks_per_row(), decoder.block_rows()), (6, 3));
    assert_eq!(decoder.size_hint(), (0, Some(18)));
}

#[test]
fn emits_blocks_in_raster_order_and_flags_new_rows() {
    let jpeg = encode_esp32_like(&test_image(48, 24), 90);

    let positions: Vec<(u16, u16, bool)> = BlockDecoder::new(&jpeg)
        .unwrap()
        .map(|block| block.map(|block| (block.column, block.row, block.starts_new_row)))
        .collect::<Result<_, _>>()
        .unwrap();

    let expected: Vec<(u16, u16, bool)> = (0..3)
        .flat_map(|row| (0..6).map(move |column| (column, row, column == 0)))
        .collect();
    assert_eq!(positions, expected);
}

#[test]
fn block_pixel_position_is_eight_times_block_index() {
    let jpeg = encode_esp32_like(&test_image(32, 16), 90);

    let last_block = BlockDecoder::new(&jpeg).unwrap().last().unwrap().unwrap();

    assert_eq!((last_block.x(), last_block.y()), (24, 8));
}

#[test]
fn iterator_is_exhausted_after_last_block() {
    let jpeg = encode_esp32_like(&test_image(16, 8), 90);
    let mut decoder = BlockDecoder::new(&jpeg).unwrap();

    assert!(decoder.next().unwrap().is_ok());
    assert!(decoder.next().unwrap().is_ok());
    assert!(decoder.next().is_none());
    assert!(decoder.next().is_none());
}

#[test]
fn matches_reference_decoder() {
    for quality in [50, 75, 90, 100] {
        let jpeg = encode_esp32_like(&test_image(64, 32), quality);

        let diff = difference(
            &decode_with_jpegblocks(&jpeg).unwrap(),
            &decode_with_image_crate(&jpeg),
        );

        assert!(
            diff.max <= 4 && diff.mean < 1.0,
            "quality {quality}: max {} mean {}",
            diff.max,
            diff.mean
        );
    }
}

#[test]
fn reproduces_source_image_at_highest_quality() {
    let source = test_image(64, 32);
    let jpeg = encode_esp32_like(&source, 100);

    let diff = difference(&decode_with_jpegblocks(&jpeg).unwrap(), &source);

    assert!(
        diff.max <= 6 && diff.mean < 1.0,
        "max {} mean {}",
        diff.max,
        diff.mean
    );
}

#[test]
fn handles_width_with_half_mcu_at_row_end() {
    let jpeg = encode_esp32_like(&test_image(40, 16), 90);

    let decoder = BlockDecoder::new(&jpeg).unwrap();
    assert_eq!(decoder.blocks_per_row(), 5);
    assert_eq!(decoder.count(), 10);

    let diff = difference(
        &decode_with_jpegblocks(&jpeg).unwrap(),
        &decode_with_image_crate(&jpeg),
    );
    assert!(
        diff.max <= 4 && diff.mean < 1.0,
        "max {} mean {}",
        diff.max,
        diff.mean
    );
}

#[test]
fn decodes_esp32_camera_resolution() {
    let jpeg = encode_esp32_like(&test_image(320, 240), 80);

    let diff = difference(
        &decode_with_jpegblocks(&jpeg).unwrap(),
        &decode_with_image_crate(&jpeg),
    );

    assert!(
        diff.max <= 4 && diff.mean < 0.5,
        "max {} mean {}",
        diff.max,
        diff.mean
    );
}

/// The real camera images in `assets/` are not checked in, without them this test checks nothing.
#[test]
fn matches_reference_decoder_for_local_camera_assets() {
    let Ok(entries) = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/assets")) else {
        return;
    };
    for path in entries.map(|entry| entry.unwrap().path()) {
        if path.extension().is_none_or(|extension| extension != "jpg") {
            continue;
        }
        let jpeg = std::fs::read(&path).unwrap();

        let diff = difference(
            &decode_with_jpegblocks(&jpeg).unwrap(),
            &decode_with_image_crate(&jpeg),
        );

        assert!(
            diff.max <= 16 && diff.mean < 0.2,
            "{path:?}: max {} mean {}",
            diff.max,
            diff.mean
        );
    }
}
