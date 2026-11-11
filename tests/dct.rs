mod common;

use std::f64::consts::{FRAC_1_SQRT_2, PI};

use common::*;
use image::{Rgb, RgbImage};
use jpegblocks::{DctBlock, DctMcus, Error, YCbCrBlock};

/// The inverse DCT as defined in the JPEG standard, in floating point.
fn inverse_dct(block: &DctBlock) -> [u8; 64] {
    let coefficients = block.to_natural();
    let scale = |frequency: usize| if frequency == 0 { FRAC_1_SQRT_2 } else { 1.0 };
    let cosine = |position: usize, frequency: usize| {
        ((2 * position + 1) as f64 * frequency as f64 * PI / 16.0).cos()
    };
    std::array::from_fn(|index| {
        let (y, x) = (index / 8, index % 8);
        let mut sum = 0.0;
        for vertical in 0..8 {
            for horizontal in 0..8 {
                sum += scale(horizontal)
                    * scale(vertical)
                    * f64::from(coefficients[vertical * 8 + horizontal])
                    * cosine(x, horizontal)
                    * cosine(y, vertical);
            }
        }
        (sum / 4.0 + 128.0).round().clamp(0.0, 255.0) as u8
    })
}

/// A gradient with some texture, so the blocks have coefficients of many frequencies.
fn textured(width: u32, height: u32) -> RgbImage {
    let mut image = gradient(width, height);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let texture = ((x * 7 + y * 13) % 23) as u8 * 3;
        pixel.0 = pixel.0.map(|value| value / 2 + texture);
    }
    image
}

fn assert_samples_match(actual: &[u8], expected: &[u8], what: &str) {
    for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        assert!(
            actual.abs_diff(*expected) <= 1,
            "{what}, sample {index}: {actual} != {expected}"
        );
    }
}

#[test]
fn reports_dimensions() {
    let jpeg = encode_esp32_like(&gradient(48, 24), 90);
    let mcus = DctMcus::new(&jpeg).unwrap();
    assert_eq!((mcus.width(), mcus.height()), (48, 24));
    assert_eq!((mcus.columns(), mcus.rows()), (3, 3));

    // 72 pixels wide: the last MCU of every row is only half inside the image.
    let jpeg = encode_esp32_like(&gradient(72, 40), 90);
    let mcus = DctMcus::new(&jpeg).unwrap();
    assert_eq!((mcus.width(), mcus.height()), (72, 40));
    assert_eq!((mcus.columns(), mcus.rows()), (5, 5));
}

#[test]
fn yields_mcus_in_raster_order() {
    let jpeg = encode_esp32_like(&gradient(72, 24), 90);
    let mcus = decode_dct_mcus(&jpeg).unwrap();

    let positions: Vec<_> = mcus.iter().map(|mcu| (mcu.column, mcu.row)).collect();
    let expected: Vec<_> = (0..3)
        .flat_map(|row| (0..5).map(move |column| (column, row)))
        .collect();
    assert_eq!(positions, expected);
    for mcu in &mcus {
        assert_eq!(mcu.starts_new_row, mcu.column == 0);
        assert_eq!((mcu.x(), mcu.y()), (mcu.column * 16, mcu.row * 8));
    }
}

#[test]
fn inverse_dct_gives_the_samples_of_ycbcr_blocks() {
    for (width, height, quality) in [(64, 24, 90), (72, 40, 60), (1080, 16, 100)] {
        let jpeg = encode_esp32_like(&textured(width, height), quality);
        let blocks = decode_ycbcr_blocks(&jpeg).unwrap();
        let block_columns = width as usize / 8;
        let block_at = |column: usize, row: usize| -> Option<&YCbCrBlock> {
            (column < block_columns).then(|| &blocks[row * block_columns + column])
        };

        let mcus = decode_dct_mcus(&jpeg).unwrap();
        assert_eq!(mcus.len(), block_columns.div_ceil(2) * height as usize / 8);
        for mcu in &mcus {
            let what = format!("{width}x{height}, MCU {}, {}", mcu.column, mcu.row);
            let blue_chroma = inverse_dct(&mcu.blue_chroma);
            let red_chroma = inverse_dct(&mcu.red_chroma);
            for half in 0..2 {
                let (column, row) = (usize::from(mcu.column) * 2 + half, usize::from(mcu.row));
                // The right half of the last MCU may lie outside of the image.
                let Some(block) = block_at(column, row) else {
                    assert_eq!((half, block_columns % 2), (1, 1), "{what}");
                    continue;
                };
                assert_samples_match(&inverse_dct(&mcu.luma[half]), &block.luma, &what);
                for (samples, expected) in [
                    (&blue_chroma, &block.blue_chroma),
                    (&red_chroma, &block.red_chroma),
                ] {
                    let (rows, _) = samples.as_chunks::<8>();
                    let half_of_chroma: Vec<u8> = rows
                        .iter()
                        .flat_map(|row| &row[half * 4..half * 4 + 4])
                        .copied()
                        .collect();
                    assert_samples_match(&half_of_chroma, expected, &what);
                }
            }
        }
    }
}

#[test]
fn uniform_colors_only_have_dequantized_dc_coefficients() {
    let colors = [[0, 0, 0], [255, 255, 255], [255, 0, 0], [128, 64, 200]];
    // A low quality has large quantization steps: 8 times the mean is only met if the
    // coefficients are dequantized.
    for quality in [100, 30] {
        for color in colors {
            let expected = rgb_to_ycbcr(color).map(|sample| 8.0 * (sample - 128.0));
            let jpeg = encode_esp32_like(&RgbImage::from_pixel(32, 16, Rgb(color)), quality);
            for mcu in decode_dct_mcus(&jpeg).unwrap() {
                let [y, cb, cr] = expected;
                for (block, expected) in mcu.blocks().into_iter().zip([y, y, cb, cr]) {
                    let deviation = (f64::from(block.coefficients[0]) - expected).abs();
                    let tolerance = if quality == 100 { 8.0 } else { 40.0 };
                    assert!(
                        deviation <= tolerance,
                        "{color:?} at quality {quality}: {} != {expected}",
                        block.coefficients[0]
                    );
                    assert_eq!(block.coefficients[1..], [0; 63]);
                    assert_eq!(block.len, u8::from(block.coefficients[0] != 0));
                }
            }
        }
    }
}

#[test]
fn coefficients_are_in_zigzag_order() {
    // Brightness changing only from left to right has only horizontal frequencies, the
    // second coefficient in zigzag order. From top to bottom it is the third one.
    let ramp = |position: u32| (position % 8 * 30) as u8;
    let left_to_right = RgbImage::from_fn(32, 16, |x, _| Rgb([ramp(x); 3]));
    let top_to_bottom = RgbImage::from_fn(32, 16, |_, y| Rgb([ramp(y); 3]));

    for (image, strong, zero) in [(left_to_right, 1, 2), (top_to_bottom, 2, 1)] {
        for mcu in decode_dct_mcus(&encode_esp32_like(&image, 95)).unwrap() {
            for block in &mcu.luma {
                // A rising ramp is the negative of the first cosine.
                assert!(block.coefficients[strong] < -300, "{block:?}");
                assert_eq!(block.coefficients[zero], 0, "{block:?}");

                let natural = block.to_natural();
                let (horizontal, vertical) = (natural[1], natural[8]);
                assert_eq!(
                    [horizontal, vertical][strong - 1],
                    block.coefficients[strong]
                );
                assert_eq!([horizontal, vertical][zero - 1], 0);
                // No frequency in the direction without changes: only the first row or the
                // first column of the natural order is used.
                for (index, &coefficient) in natural.iter().enumerate() {
                    let other_direction = if strong == 1 { index / 8 } else { index % 8 };
                    if other_direction > 0 {
                        assert_eq!(coefficient, 0, "{index}: {natural:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn natural_order_holds_every_coefficient_once() {
    let block = DctBlock {
        coefficients: std::array::from_fn(|index| index as i16 + 1),
        len: 64,
    };
    let natural = block.to_natural();
    let mut sorted = natural;
    sorted.sort_unstable();
    assert_eq!(sorted, block.coefficients);
    // The start of the zigzag: right, down left, down, up right, up right, right.
    let frequencies = [(0, 0), (1, 0), (0, 1), (0, 2), (1, 1), (2, 0), (3, 0)];
    for (index, (horizontal, vertical)) in frequencies.into_iter().enumerate() {
        assert_eq!(natural[vertical * 8 + horizontal], index as i16 + 1);
    }
    assert_eq!(natural[63], 64);
}

#[test]
fn len_ends_after_the_last_coefficient_that_is_not_zero() {
    let jpeg = encode_esp32_like(&textured(72, 40), 60);
    let mut lens = Vec::new();
    for mcu in decode_dct_mcus(&jpeg).unwrap() {
        for block in mcu.blocks() {
            let len = usize::from(block.len);
            assert!(block.coefficients[len..].iter().all(|&value| value == 0));
            if len > 0 {
                assert_ne!(block.coefficients[len - 1], 0);
            }
            lens.push(len);
        }
    }
    // The texture needs more than the DC coefficient, the quantization removes the rest.
    assert!(lens.iter().any(|&len| len > 8), "{lens:?}");
    assert!(lens.iter().any(|&len| len < 64), "{lens:?}");
}

#[test]
fn size_hint_counts_down_remaining_mcus() {
    let jpeg = encode_esp32_like(&gradient(40, 16), 90);
    let mut mcus = DctMcus::new(&jpeg).unwrap();
    assert_eq!(mcus.size_hint(), (0, Some(6)));
    mcus.next().unwrap().unwrap();
    assert_eq!(mcus.size_hint(), (0, Some(5)));
    assert_eq!(mcus.by_ref().count(), 5);
    assert_eq!(mcus.size_hint(), (0, Some(0)));
    assert!(mcus.next().is_none());
}

#[test]
fn reports_the_same_errors_as_blocks() {
    // 24 pixels wide: the end of the image follows an MCU that is only half inside of it.
    for width in [24, 32] {
        let jpeg = encode_esp32_like(&gradient(width, 16), 90);
        assert!(decode_dct_mcus(&jpeg).is_ok());
        let without_end_of_image = &jpeg[..jpeg.len() - 2];
        assert_eq!(
            decode_dct_mcus(without_end_of_image),
            Err(Error::MissingEndOfImage)
        );

        let mut header_only = jpeg.clone();
        header_only.truncate(20);
        assert_eq!(
            DctMcus::new(&header_only).err(),
            jpegblocks::Blocks::new(&header_only).err()
        );
    }
}

#[test]
fn iterator_stops_after_first_error() {
    let jpeg = encode_esp32_like(&gradient(64, 32), 90);
    let truncated = &jpeg[..jpeg.len() / 2 + 300];

    let mut mcus = DctMcus::new(truncated).unwrap();
    let items: Vec<_> = mcus.by_ref().collect();

    assert_eq!(items.last(), Some(&Err(Error::UnexpectedEndOfData)));
    assert!(items[..items.len() - 1].iter().all(Result::is_ok));
    assert_eq!(mcus.size_hint(), (0, Some(0)));
    assert!(mcus.next().is_none());
}
