#![allow(dead_code)]

use image::{ImageFormat, RgbImage};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use jpegblocks::{BlockDecoder, Error};

/// Smooth color gradients (cheap to subsample) overlaid with a sharp gray pattern (exercises AC coefficients).
pub fn test_image(width: u32, height: u32) -> RgbImage {
    RgbImage::from_fn(width, height, |x, y| {
        let texture = if (x / 3 + y / 5) % 4 == 0 { 40 } else { 0 };
        let red = 20 + x * 160 / width;
        let green = 20 + y * 160 / height;
        let blue = 100 + (x + y) * 50 / (width + height);
        image::Rgb([red + texture, green + texture, blue + texture].map(|channel| channel as u8))
    })
}

pub fn encode(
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

/// Encodes like an ESP32 camera: baseline, 4:2:2, standard Huffman tables.
pub fn encode_esp32_like(image: &RgbImage, quality: u8) -> Vec<u8> {
    encode(image, quality, |_| {})
}

pub fn decode_with_jpegblocks(jpeg: &[u8]) -> Result<RgbImage, Error> {
    let decoder = BlockDecoder::new(jpeg)?;
    let mut image = RgbImage::new(u32::from(decoder.width()), u32::from(decoder.height()));
    for block in decoder {
        let block = block?;
        for (index, pixel) in block.pixels.iter().enumerate() {
            let x = u32::from(block.x()) + index as u32 % 8;
            let y = u32::from(block.y()) + index as u32 / 8;
            image.put_pixel(x, y, image::Rgb(*pixel));
        }
    }
    Ok(image)
}

pub fn decode_with_image_crate(jpeg: &[u8]) -> RgbImage {
    image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg)
        .unwrap()
        .to_rgb8()
}

pub struct Difference {
    pub max: u8,
    pub mean: f64,
}

pub fn difference(a: &RgbImage, b: &RgbImage) -> Difference {
    assert_eq!(a.dimensions(), b.dimensions());
    let differences: Vec<u8> = a
        .as_raw()
        .iter()
        .zip(b.as_raw())
        .map(|(a, b)| a.abs_diff(*b))
        .collect();
    Difference {
        max: differences.iter().copied().max().unwrap_or(0),
        mean: differences.iter().map(|&d| f64::from(d)).sum::<f64>() / differences.len() as f64,
    }
}
