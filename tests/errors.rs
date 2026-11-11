mod common;

use common::*;
use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, ImageEncoder, Rgb, RgbImage};
use jpeg_encoder::SamplingFactor;
use jpegblocks::{Blocks, Error};

fn header_error(jpeg: &[u8]) -> Error {
    Blocks::new(jpeg).err().expect("header must be rejected")
}

fn encode_with_image_crate(
    pixels: &[u8],
    width: u32,
    height: u32,
    color_type: ExtendedColorType,
) -> Vec<u8> {
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 90)
        .write_image(pixels, width, height, color_type)
        .unwrap();
    jpeg
}

/// Applies a deterministic xorshift sequence so that failures are reproducible.
fn pseudo_random_sequence(seed: u32) -> impl Iterator<Item = u32> {
    let mut state = seed;
    std::iter::repeat_with(move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    })
}

#[test]
fn rejects_non_jpeg_data() {
    assert_eq!(header_error(b""), Error::NotAJpeg);
    assert_eq!(header_error(b"\x89PNG\r\n\x1a\n"), Error::NotAJpeg);
    assert_eq!(header_error(&[0xFF]), Error::NotAJpeg);
}

#[test]
fn rejects_444_sampling_of_image_crate() {
    let image = gradient(32, 16);
    let jpeg = encode_with_image_crate(image.as_raw(), 32, 16, ExtendedColorType::Rgb8);

    assert!(matches!(
        header_error(&jpeg),
        Error::UnsupportedSampling {
            horizontal: 1,
            vertical: 1,
            ..
        }
    ));
}

#[test]
fn rejects_grayscale() {
    let jpeg = encode_with_image_crate(&[128; 32 * 16], 32, 16, ExtendedColorType::L8);

    assert_eq!(
        header_error(&jpeg),
        Error::UnsupportedComponentCount { count: 1 }
    );
}

#[test]
fn rejects_420_sampling() {
    let jpeg = encode_with(&gradient(32, 16), 90, |encoder| {
        encoder.set_sampling_factor(SamplingFactor::F_2_2)
    });

    assert!(matches!(
        header_error(&jpeg),
        Error::UnsupportedSampling {
            horizontal: 2,
            vertical: 2,
            ..
        }
    ));
}

#[test]
fn rejects_progressive() {
    let jpeg = encode_with(&gradient(32, 16), 90, |encoder| {
        encoder.set_progressive(true)
    });

    assert_eq!(
        header_error(&jpeg),
        Error::UnsupportedFrameType { marker: 0xC2 }
    );
}

#[test]
fn rejects_restart_intervals() {
    let jpeg = encode_with(&gradient(32, 16), 90, |encoder| {
        encoder.set_restart_interval(2)
    });

    assert_eq!(
        header_error(&jpeg),
        Error::UnsupportedRestartInterval { interval: 2 }
    );
}

#[test]
fn rejects_non_interleaved_scans() {
    let jpeg = encode_with(&gradient(32, 16), 90, |encoder| {
        encoder.set_optimized_huffman_tables(true)
    });

    assert_eq!(header_error(&jpeg), Error::UnsupportedScan);
}

#[test]
fn rejects_dimensions_not_aligned_to_blocks() {
    for (width, height) in [(20, 16), (32, 12), (8, 4), (33, 17)] {
        let jpeg = encode_esp32_like(&RgbImage::from_pixel(width, height, Rgb([10, 20, 30])), 90);

        assert_eq!(
            header_error(&jpeg),
            Error::UnsupportedDimensions {
                width: width as u16,
                height: height as u16
            }
        );
    }
}

#[test]
fn rejects_missing_end_of_image() {
    let jpeg = encode_esp32_like(&gradient(32, 16), 90);
    let without_end_marker = &jpeg[..jpeg.len() - 2];

    let error = decode_blocks(without_end_marker).unwrap_err();

    assert_eq!(error, Error::MissingEndOfImage);
}

#[test]
fn every_truncation_fails_with_error() {
    let jpeg = encode_esp32_like(&gradient(48, 16), 90);
    let entropy_data_start = jpeg.len() - split_segments(&jpeg).last().unwrap().bytes.len();

    for length in 0..jpeg.len() {
        let truncated = &jpeg[..length];
        let error = decode_blocks(truncated).unwrap_err();
        if length < entropy_data_start {
            assert!(
                matches!(error, Error::NotAJpeg | Error::UnexpectedEndOfData),
                "length {length}: {error:?}"
            );
        }
        // The same MCUs are decoded the same way, only the inverse DCT is left out.
        assert_eq!(decode_dct_mcus(truncated).unwrap_err(), error);
    }
}

#[test]
fn corrupt_data_never_panics() {
    let jpeg = encode_esp32_like(&gradient(64, 32), 80);
    let mut random = pseudo_random_sequence(0x1234_5678);

    for _ in 0..3000 {
        let mut corrupted = jpeg.clone();
        let changes = 1 + random.next().unwrap() % 4;
        for _ in 0..changes {
            let position = random.next().unwrap() as usize % corrupted.len();
            corrupted[position] = random.next().unwrap() as u8;
        }
        let _ = decode_blocks(&corrupted);
        let _ = decode_dct_mcus(&corrupted);
    }
}

#[test]
fn iterator_stops_after_first_error() {
    let jpeg = encode_esp32_like(&gradient(64, 32), 90);
    let truncated = &jpeg[..jpeg.len() / 2 + 300];

    let items: Vec<_> = Blocks::new(truncated).unwrap().collect();

    assert!(items.last().unwrap().is_err());
    assert!(items[..items.len() - 1].iter().all(Result::is_ok));
}

#[test]
fn errors_have_readable_messages() {
    let message = Error::UnsupportedSampling {
        component: 1,
        horizontal: 2,
        vertical: 2,
    }
    .to_string();

    assert_eq!(
        message,
        "unsupported sampling factor 2x2 of component 1, only YCbCr 4:2:2 (Y 2x1, Cb 1x1, Cr 1x1) is supported"
    );
}
