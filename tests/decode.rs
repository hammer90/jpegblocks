mod common;

use common::*;
use image::{Rgb, RgbImage};
use jpegblocks::Blocks;

#[test]
fn reports_dimensions() {
    let jpeg = encode_esp32_like(&gradient(48, 24), 90);
    let blocks = Blocks::new(&jpeg).unwrap();
    assert_eq!((blocks.width(), blocks.height()), (48, 24));
    assert_eq!((blocks.columns(), blocks.rows()), (6, 3));
}

#[test]
fn yields_blocks_in_raster_order() {
    let jpeg = encode_esp32_like(&gradient(64, 24), 90);
    let blocks = decode_blocks(&jpeg).unwrap();

    let positions: Vec<_> = blocks
        .iter()
        .map(|block| (block.column, block.row))
        .collect();
    let expected: Vec<_> = (0..3)
        .flat_map(|row| (0..8).map(move |column| (column, row)))
        .collect();
    assert_eq!(positions, expected);
    for block in &blocks {
        assert_eq!(block.starts_new_row, block.column == 0);
        assert_eq!((block.x(), block.y()), (block.column * 8, block.row * 8));
    }
}

#[test]
fn size_hint_counts_down_remaining_blocks() {
    let jpeg = encode_esp32_like(&gradient(32, 16), 90);
    let mut blocks = Blocks::new(&jpeg).unwrap();
    assert_eq!(blocks.size_hint(), (0, Some(8)));
    blocks.next().unwrap().unwrap();
    assert_eq!(blocks.size_hint(), (0, Some(7)));
    assert_eq!(blocks.by_ref().count(), 7);
    assert_eq!(blocks.size_hint(), (0, Some(0)));
    assert!(blocks.next().is_none());
}

#[test]
fn matches_reference_decoder() {
    let source = gradient(160, 120);
    let jpeg = encode_esp32_like(&source, 75);
    let reference = image::load_from_memory(&jpeg).unwrap().to_rgb8();

    let decoded = assemble(&decode_blocks(&jpeg).unwrap(), 160, 120);

    let difference = difference(&decoded, &reference);
    assert!(difference.mean < 0.5, "mean difference {}", difference.mean);
    assert!(difference.max <= 4, "max difference {}", difference.max);
}

#[test]
fn matches_source_at_high_quality() {
    let source = gradient(96, 64);
    let jpeg = encode_esp32_like(&source, 100);

    let decoded = assemble(&decode_blocks(&jpeg).unwrap(), 96, 64);

    let difference = difference(&decoded, &source);
    assert!(difference.mean < 1.5, "mean difference {}", difference.mean);
    assert!(difference.max <= 8, "max difference {}", difference.max);
}

#[test]
fn decodes_uniform_colors() {
    let colors = [
        [0, 0, 0],
        [255, 255, 255],
        [255, 0, 0],
        [0, 255, 0],
        [0, 0, 255],
        [128, 64, 200],
    ];
    for color in colors {
        let jpeg = encode_esp32_like(&RgbImage::from_pixel(32, 16, Rgb(color)), 100);
        for block in decode_blocks(&jpeg).unwrap() {
            for pixel in block.pixels {
                for (actual, expected) in pixel.into_iter().zip(color) {
                    assert!(actual.abs_diff(expected) <= 3, "{pixel:?} != {color:?}");
                }
            }
        }
    }
}

#[test]
fn every_block_gets_its_own_color() {
    let palette = [
        [220, 30, 30],
        [30, 200, 40],
        [40, 40, 220],
        [230, 220, 40],
        [30, 210, 220],
        [210, 40, 200],
    ];
    let color_of_block =
        |column: u32, row: u32| palette[((column + 2 * row) % palette.len() as u32) as usize];
    let source = RgbImage::from_fn(64, 32, |x, y| Rgb(color_of_block(x / 8, y / 8)));
    let jpeg = encode_esp32_like(&source, 95);

    for block in decode_blocks(&jpeg).unwrap() {
        let expected = color_of_block(u32::from(block.column), u32::from(block.row));
        for channel in 0..3 {
            let mean = block
                .pixels
                .iter()
                .map(|pixel| u32::from(pixel[channel]))
                .sum::<u32>()
                / 64;
            let deviation = mean.abs_diff(u32::from(expected[channel]));
            assert!(
                deviation <= 12,
                "block {}/{} channel {channel}: {mean} != {}",
                block.column,
                block.row,
                expected[channel]
            );
        }
    }
}

#[test]
fn decodes_esp32_segment_layout() {
    const START_OF_FRAME: u8 = 0xC0;
    const START_OF_SCAN: u8 = 0xDA;
    let jpeg = encode_esp32_like(&gradient(48, 16), 80);
    let mut segments = split_segments(&jpeg);
    segments.sort_by_key(|segment| match segment.marker {
        START_OF_FRAME => 1,
        START_OF_SCAN => 2,
        _ => 0,
    });
    let tables_before_frame = join_segments(segments.iter().map(|segment| segment.bytes));

    assert_eq!(
        decode_blocks(&tables_before_frame).unwrap(),
        decode_blocks(&jpeg).unwrap()
    );
}

#[test]
fn ignores_application_and_comment_segments() {
    let source = gradient(32, 16);
    let jpeg = encode_esp32_like(&source, 80);
    let exif_and_comment: [&[u8]; 2] = [
        &[0xFF, 0xE1, 0x00, 0x06, b'E', b'x', b'i', b'f'],
        &[0xFF, 0xFE, 0x00, 0x04, b'h', b'i'],
    ];
    let segments = split_segments(&jpeg);
    let with_extras = join_segments(
        exif_and_comment
            .into_iter()
            .chain(segments.iter().map(|segment| segment.bytes)),
    );

    assert_eq!(
        decode_blocks(&with_extras).unwrap(),
        decode_blocks(&jpeg).unwrap()
    );
}

#[test]
fn decodes_widths_ending_with_half_an_mcu() {
    let wide_gradient = gradient(1080, 16);
    for width in [8, 24, 1080] {
        let source = image::imageops::crop_imm(&wide_gradient, 0, 0, width, 16).to_image();
        let jpeg = encode_esp32_like(&source, 90);
        let reference = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        let blocks = decode_blocks(&jpeg).unwrap();

        let positions: Vec<_> = blocks
            .iter()
            .map(|block| (block.column, block.row))
            .collect();
        let columns = (width / 8) as u16;
        let expected: Vec<_> = (0..2)
            .flat_map(|row| (0..columns).map(move |column| (column, row)))
            .collect();
        assert_eq!(positions, expected, "width {width}");

        let difference = difference(&assemble(&blocks, width, 16), &reference);
        assert!(
            difference.mean < 0.5,
            "width {width}: mean difference {}",
            difference.mean
        );
        assert!(
            difference.max <= 4,
            "width {width}: max difference {}",
            difference.max
        );
    }
}

#[test]
fn half_mcu_at_the_end_still_requires_end_of_image() {
    let jpeg = encode_esp32_like(&gradient(24, 16), 90);
    let without_end_of_image = &jpeg[..jpeg.len() - 2];

    let result: Result<Vec<_>, _> = Blocks::new(without_end_of_image).unwrap().collect();
    assert_eq!(result, Err(jpegblocks::Error::MissingEndOfImage));
}
