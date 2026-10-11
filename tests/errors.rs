mod common;

use common::{decode_with_jpegblocks, encode, encode_esp32_like, test_image};
use image::ImageEncoder;
use image::codecs::jpeg::JpegEncoder;
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use jpegblocks::{BlockDecoder, Error};

fn header_error(jpeg: &[u8]) -> Error {
    BlockDecoder::new(jpeg)
        .err()
        .expect("header should be rejected")
}

#[test]
fn rejects_data_which_is_not_a_jpeg() {
    assert_eq!(header_error(b""), Error::NotAJpeg);
    assert_eq!(header_error(b"\x89PNG\r\n\x1a\n"), Error::NotAJpeg);
}

#[test]
fn rejects_unsubsampled_chroma_as_written_by_image_crate() {
    let image = test_image(32, 16);
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 90)
        .write_image(image.as_raw(), 32, 16, image::ExtendedColorType::Rgb8)
        .unwrap();

    assert_eq!(
        header_error(&jpeg),
        Error::UnsupportedSampling {
            component: 0,
            horizontal: 1,
            vertical: 1
        }
    );
}

#[test]
fn rejects_420_subsampling() {
    let jpeg = encode(&test_image(32, 16), 90, |encoder| {
        encoder.set_sampling_factor(SamplingFactor::F_2_2)
    });

    assert_eq!(
        header_error(&jpeg),
        Error::UnsupportedSampling {
            component: 0,
            horizontal: 2,
            vertical: 2
        }
    );
}

#[test]
fn rejects_grayscale() {
    let mut jpeg = Vec::new();
    Encoder::new(&mut jpeg, 90)
        .encode(&[128; 16 * 8], 16, 8, ColorType::Luma)
        .unwrap();

    assert_eq!(
        header_error(&jpeg),
        Error::UnsupportedComponentCount { count: 1 }
    );
}

#[test]
fn rejects_progressive() {
    let jpeg = encode(&test_image(32, 16), 90, |encoder| {
        encoder.set_progressive(true)
    });

    assert_eq!(
        header_error(&jpeg),
        Error::UnsupportedProcess { marker: 0xC2 }
    );
}

#[test]
fn rejects_restart_intervals() {
    let jpeg = encode(&test_image(32, 16), 90, |encoder| {
        encoder.set_restart_interval(1)
    });

    assert_eq!(header_error(&jpeg), Error::UnsupportedRestartInterval);
}

#[test]
fn rejects_dimensions_which_are_not_multiples_of_eight() {
    let jpeg = encode_esp32_like(&test_image(20, 12), 90);

    assert_eq!(
        header_error(&jpeg),
        Error::UnsupportedDimensions {
            width: 20,
            height: 12
        }
    );
}

#[test]
fn errors_are_human_readable() {
    let message = Error::UnsupportedSampling {
        component: 0,
        horizontal: 1,
        vertical: 1,
    }
    .to_string();

    assert!(message.contains("4:2:2"), "{message}");
}

#[test]
fn truncated_scan_data_yields_error_instead_of_garbage() {
    let jpeg = encode_esp32_like(&test_image(32, 16), 90);
    let without_end_of_image = jpeg.len() - 2;

    assert!(decode_with_jpegblocks(&jpeg[..without_end_of_image]).is_ok());
    for length in 0..without_end_of_image {
        assert!(
            decode_with_jpegblocks(&jpeg[..length]).is_err(),
            "prefix of {length} bytes decoded"
        );
    }
}

#[test]
fn iterator_stops_after_first_error() {
    let jpeg = encode_esp32_like(&test_image(64, 32), 90);
    let truncated = &jpeg[..jpeg.len() / 2];

    let results: Vec<_> = BlockDecoder::new(truncated).unwrap().collect();

    assert!(results.last().unwrap().is_err());
    assert!(results[..results.len() - 1].iter().all(Result::is_ok));
}

#[test]
fn corrupted_data_never_panics() {
    let jpeg = encode_esp32_like(&test_image(48, 16), 75);
    let mut random_state = 0x2545_F491_4F6C_DD1Du64;
    let mut next_random = move || {
        random_state ^= random_state << 13;
        random_state ^= random_state >> 7;
        random_state ^= random_state << 17;
        random_state
    };

    for _ in 0..20_000 {
        let mut corrupted = jpeg.clone();
        for _ in 0..1 + next_random() % 4 {
            let position = (next_random() % corrupted.len() as u64) as usize;
            corrupted[position] = next_random() as u8;
        }
        if let Ok(decoder) = BlockDecoder::new(&corrupted) {
            decoder.for_each(drop);
        }
    }
}
