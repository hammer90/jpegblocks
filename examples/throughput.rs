//! Decodes a synthetic camera-like image many times and prints the time per image for every
//! iterator and Huffman lookup. Add `--features alloc` to include `HeapLookup`:
//! `cargo run --release --example throughput --features alloc`.

use std::hint::black_box;
use std::time::{Duration, Instant};

use image::{Rgb, RgbImage};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use jpegblocks::{Blocks, DctMcus, HuffmanLookup, NoLookup, StackLookup, YCbCrBlocks};

const WIDTH: u16 = 640;
const HEIGHT: u16 = 480;
const QUALITY: u8 = 85;

fn main() {
    let jpeg = encode(&textured_image());
    println!("{WIDTH}x{HEIGHT}, quality {QUALITY}, {} bytes", jpeg.len());
    measure("NoLookup", &jpeg, NoLookup);
    measure("StackLookup", &jpeg, StackLookup);
    #[cfg(feature = "alloc")]
    measure("HeapLookup", &jpeg, jpegblocks::HeapLookup);
}

fn measure<L: HuffmanLookup + Copy>(name: &str, jpeg: &[u8], lookup: L) {
    println!("{name}:");
    report("Blocks", || {
        let blocks = Blocks::with_lookup(jpeg, lookup).unwrap();
        blocks
            .map(|b| b.unwrap().pixels[0][0])
            .fold(0, u8::wrapping_add)
    });
    report("YCbCrBlocks", || {
        let blocks = YCbCrBlocks::with_lookup(jpeg, lookup).unwrap();
        blocks.map(|b| b.unwrap().luma[0]).fold(0, u8::wrapping_add)
    });
    report("DctMcus", || {
        let mcus = DctMcus::with_lookup(jpeg, lookup).unwrap();
        mcus.map(|m| m.unwrap().luma[0].len)
            .fold(0, u8::wrapping_add)
    });
}

/// Best of many short batches, which is less disturbed by other processes than the mean.
fn report(name: &str, mut decode: impl FnMut() -> u8) {
    let start = Instant::now();
    let mut best = Duration::MAX;
    while start.elapsed() < Duration::from_secs(3) {
        let batch = Instant::now();
        for _ in 0..5 {
            black_box(decode());
        }
        best = best.min(batch.elapsed() / 5);
    }
    println!("{name:>12}: {:>6.2} ms per image", best.as_secs_f64() * 1e3);
}

/// Smooth shapes plus sensor-like noise, so there are plenty of AC coefficients to decode.
fn textured_image() -> RgbImage {
    let mut state = 0x1234_5678u32;
    RgbImage::from_fn(u32::from(WIDTH), u32::from(HEIGHT), |x, y| {
        let base = |offset: u32| {
            let wave = ((x * 7 + y * 3 + offset) % 256) as i32;
            let ring = ((x as i32 - 320).pow(2) + (y as i32 - 240).pow(2)) / 97 % 256;
            (wave + ring) / 2
        };
        let mut channel = |offset: u32| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (state >> 24) as i32 % 24 - 12;
            (base(offset) + noise).clamp(0, 255) as u8
        };
        Rgb([channel(0), channel(85), channel(170)])
    })
}

fn encode(image: &RgbImage) -> Vec<u8> {
    let mut jpeg = Vec::new();
    let mut encoder = Encoder::new(&mut jpeg, QUALITY);
    encoder.set_sampling_factor(SamplingFactor::F_2_1);
    encoder
        .encode(image.as_raw(), WIDTH, HEIGHT, ColorType::Rgb)
        .unwrap();
    jpeg
}
