mod common;

use common::*;
use image::{Rgb, RgbImage};
use jpegblocks::{Blocks, Error, YCbCrBlocks};

#[test]
fn reports_dimensions() {
    let jpeg = encode_esp32_like(&gradient(48, 24), 90);
    let blocks = YCbCrBlocks::new(&jpeg).unwrap();
    assert_eq!((blocks.width(), blocks.height()), (48, 24));
    assert_eq!((blocks.columns(), blocks.rows()), (6, 3));
}

#[test]
fn converted_to_rgb_equals_blocks() {
    // 72 pixels wide: the last MCU of every row is only half used.
    for (width, height) in [(64, 24), (72, 40), (1080, 16)] {
        let jpeg = encode_esp32_like(&gradient(width, height), 85);
        let ycbcr = decode_ycbcr_blocks(&jpeg).unwrap();
        let rgb = decode_blocks(&jpeg).unwrap();
        assert_eq!(ycbcr.len(), rgb.len(), "{width}x{height}");
        for (ycbcr, rgb) in ycbcr.iter().zip(&rgb) {
            assert_eq!(ycbcr.to_rgb(), *rgb, "{width}x{height}");
            assert_eq!((ycbcr.x(), ycbcr.y()), (rgb.x(), rgb.y()));
            assert_eq!(ycbcr.starts_new_row, rgb.starts_new_row);
        }
    }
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
        let [y, cb, cr] = rgb_to_ycbcr(color);
        let jpeg = encode_esp32_like(&RgbImage::from_pixel(32, 16, Rgb(color)), 100);
        for block in decode_ycbcr_blocks(&jpeg).unwrap() {
            let channels = [
                (&block.luma[..], y),
                (&block.blue_chroma[..], cb),
                (&block.red_chroma[..], cr),
            ];
            for (samples, expected) in channels {
                for &sample in samples {
                    let deviation = (f64::from(sample) - expected).abs();
                    assert!(deviation <= 2.0, "{color:?}: {sample} != {expected}");
                }
            }
        }
    }
}

#[test]
fn chroma_has_one_sample_per_two_pixels() {
    // Every pair of pixels gets its own color, so each chroma sample is predictable. Pairs never
    // span two blocks, so the chroma of a block only depends on its own pixels.
    let color_of_pair = |pair: u32, y: u32| {
        [
            (pair * 37 % 256) as u8,
            (y * 29 % 256) as u8,
            ((pair * 11 + y * 7) % 256) as u8,
        ]
    };
    let (width, height) = (48, 16);
    let source = RgbImage::from_fn(width, height, |x, y| Rgb(color_of_pair(x / 2, y)));
    let jpeg = encode_esp32_like(&source, 100);

    let mut max_deviation = 0.0_f64;
    for block in decode_ycbcr_blocks(&jpeg).unwrap() {
        for row in 0..8 {
            for column in 0..4 {
                let pair = u32::from(block.x()) / 2 + column;
                let y = u32::from(block.y()) + row;
                let [_, cb, cr] = rgb_to_ycbcr(color_of_pair(pair, y));
                let index = (row * 4 + column) as usize;
                for (sample, expected) in [
                    (block.blue_chroma[index], cb),
                    (block.red_chroma[index], cr),
                ] {
                    max_deviation = max_deviation.max((f64::from(sample) - expected).abs());
                }
            }
        }
    }
    assert!(max_deviation <= 6.0, "max deviation {max_deviation}");
}

#[test]
fn size_hint_counts_down_remaining_blocks() {
    let jpeg = encode_esp32_like(&gradient(32, 16), 90);
    let mut blocks = YCbCrBlocks::new(&jpeg).unwrap();
    assert_eq!(blocks.size_hint(), (0, Some(8)));
    blocks.next().unwrap().unwrap();
    assert_eq!(blocks.size_hint(), (0, Some(7)));
    assert_eq!(blocks.by_ref().count(), 7);
    assert!(blocks.next().is_none());
}

#[test]
fn reports_the_same_errors_as_blocks() {
    let jpeg = encode_esp32_like(&gradient(24, 16), 90);
    let without_end_of_image = &jpeg[..jpeg.len() - 2];

    let result: Result<Vec<_>, _> = YCbCrBlocks::new(without_end_of_image).unwrap().collect();
    assert_eq!(result, Err(Error::MissingEndOfImage));
    let mut header_only = jpeg.clone();
    header_only.truncate(20);
    assert_eq!(
        YCbCrBlocks::new(&header_only).err(),
        Blocks::new(&header_only).err()
    );
}
