#![allow(dead_code)]

use image::{Rgb, RgbImage};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use jpegblocks::{Block, Blocks, DctMcu, DctMcus, Error, YCbCrBlock, YCbCrBlocks};

/// Encodes like the ESP32 camera: baseline YCbCr 4:2:2 with the standard Huffman tables.
pub fn encode_esp32_like(image: &RgbImage, quality: u8) -> Vec<u8> {
    encode_with(image, quality, |_| {})
}

pub fn encode_with(
    image: &RgbImage,
    quality: u8,
    configure: impl FnOnce(&mut Encoder<&mut Vec<u8>>),
) -> Vec<u8> {
    let mut jpeg = Vec::new();
    let mut encoder = Encoder::new(&mut jpeg, quality);
    encoder.set_sampling_factor(SamplingFactor::F_2_1);
    configure(&mut encoder);
    encoder
        .encode(
            image.as_raw(),
            image.width() as u16,
            image.height() as u16,
            ColorType::Rgb,
        )
        .unwrap();
    jpeg
}

pub fn gradient(width: u32, height: u32) -> RgbImage {
    RgbImage::from_fn(width, height, |x, y| {
        Rgb([
            (x * 255 / (width - 1)) as u8,
            (y * 255 / (height - 1)) as u8,
            ((x + y) * 255 / (width + height - 2)) as u8,
        ])
    })
}

pub fn decode_blocks(jpeg: &[u8]) -> Result<Vec<Block>, Error> {
    Blocks::new(jpeg)?.collect()
}

pub fn decode_ycbcr_blocks(jpeg: &[u8]) -> Result<Vec<YCbCrBlock>, Error> {
    YCbCrBlocks::new(jpeg)?.collect()
}

pub fn decode_dct_mcus(jpeg: &[u8]) -> Result<Vec<DctMcu>, Error> {
    DctMcus::new(jpeg)?.collect()
}

/// JFIF RGB to YCbCr, the color space the JPEG stores.
pub fn rgb_to_ycbcr([red, green, blue]: [u8; 3]) -> [f64; 3] {
    let (red, green, blue) = (f64::from(red), f64::from(green), f64::from(blue));
    [
        0.299 * red + 0.587 * green + 0.114 * blue,
        128.0 - 0.168_736 * red - 0.331_264 * green + 0.5 * blue,
        128.0 + 0.5 * red - 0.418_688 * green - 0.081_312 * blue,
    ]
}

pub fn assemble(blocks: &[Block], width: u32, height: u32) -> RgbImage {
    let mut image = RgbImage::new(width, height);
    for block in blocks {
        for (index, pixel) in block.pixels.iter().enumerate() {
            let x = u32::from(block.x()) + index as u32 % 8;
            let y = u32::from(block.y()) + index as u32 / 8;
            image.put_pixel(x, y, Rgb(*pixel));
        }
    }
    image
}

pub struct Difference {
    pub mean: f64,
    pub max: u8,
}

pub fn difference(actual: &RgbImage, expected: &RgbImage) -> Difference {
    assert_eq!(actual.dimensions(), expected.dimensions());
    let differences: Vec<u8> = actual
        .as_raw()
        .iter()
        .zip(expected.as_raw())
        .map(|(a, b)| a.abs_diff(*b))
        .collect();
    let sum: u64 = differences.iter().map(|&d| u64::from(d)).sum();
    Difference {
        mean: sum as f64 / differences.len() as f64,
        max: differences.into_iter().max().unwrap(),
    }
}

pub struct Segment<'a> {
    pub marker: u8,
    pub bytes: &'a [u8],
}

/// Splits a JPEG into its header segments, the last one being the scan including all following data.
pub fn split_segments(jpeg: &[u8]) -> Vec<Segment<'_>> {
    const START_OF_SCAN: u8 = 0xDA;
    let mut segments = Vec::new();
    let mut position = 2;
    loop {
        let marker = jpeg[position + 1];
        if marker == START_OF_SCAN {
            segments.push(Segment {
                marker,
                bytes: &jpeg[position..],
            });
            return segments;
        }
        let length = usize::from(u16::from_be_bytes([jpeg[position + 2], jpeg[position + 3]]));
        segments.push(Segment {
            marker,
            bytes: &jpeg[position..position + 2 + length],
        });
        position += 2 + length;
    }
}

pub fn join_segments<'a>(segments: impl IntoIterator<Item = &'a [u8]>) -> Vec<u8> {
    let mut jpeg = vec![0xFF, 0xD8];
    for segment in segments {
        jpeg.extend_from_slice(segment);
    }
    jpeg
}

/// Gradient plus deterministic noise, so that the entropy coded data uses plenty of different
/// Huffman codes, long ones included.
pub fn noisy(width: u32, height: u32, seed: u32) -> RgbImage {
    let base = gradient(width, height);
    let mut state = seed;
    RgbImage::from_fn(width, height, |x, y| {
        let Rgb(pixel) = *base.get_pixel(x, y);
        Rgb(pixel.map(|channel| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (state >> 24) as i32 % 64 - 32;
            (i32::from(channel) + noise).clamp(0, 255) as u8
        }))
    })
}
