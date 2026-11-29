//! The Huffman lookup tables must not change anything but the speed: every iterator yields
//! the same items and errors with all of them, for valid, corrupt and truncated files.

mod common;

use common::*;
use jpegblocks::{
    Block, Blocks, DctMcu, DctMcus, Error, HuffmanLookup, StackLookup, YCbCrBlock, YCbCrBlocks,
};

#[derive(Debug, PartialEq)]
struct Decoded {
    blocks: Vec<Result<Block, Error>>,
    ycbcr_blocks: Vec<Result<YCbCrBlock, Error>>,
    dct_mcus: Vec<Result<DctMcu, Error>>,
    header_error: Option<Error>,
}

/// All items, empty if the header is rejected.
fn collect<I: Iterator>(iterator: Result<I, Error>) -> Vec<I::Item> {
    iterator.map(Iterator::collect).unwrap_or_default()
}

fn decode<L: HuffmanLookup + Copy>(jpeg: &[u8], lookup: L) -> Decoded {
    let header_error = Blocks::with_lookup(jpeg, lookup).err();
    Decoded {
        blocks: collect(Blocks::with_lookup(jpeg, lookup)),
        ycbcr_blocks: collect(YCbCrBlocks::with_lookup(jpeg, lookup)),
        dct_mcus: collect(DctMcus::with_lookup(jpeg, lookup)),
        header_error,
    }
}

/// Compares every lookup with the decoding without lookup tables.
fn assert_lookups_agree(jpeg: &[u8], context: &str) {
    let expected = decode(jpeg, jpegblocks::NoLookup);
    assert_eq!(
        decode(jpeg, StackLookup),
        expected,
        "StackLookup, {context}"
    );
    #[cfg(feature = "alloc")]
    assert_eq!(
        decode(jpeg, jpegblocks::HeapLookup),
        expected,
        "HeapLookup, {context}"
    );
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
fn new_uses_no_lookup() {
    let jpeg = encode_esp32_like(&gradient(32, 16), 90);
    let _: Blocks<'_, jpegblocks::NoLookup> = Blocks::new(&jpeg).unwrap();
    let _: YCbCrBlocks<'_, jpegblocks::NoLookup> = YCbCrBlocks::new(&jpeg).unwrap();
    let _: DctMcus<'_, jpegblocks::NoLookup> = DctMcus::new(&jpeg).unwrap();
}

#[test]
fn lookups_decode_valid_images_identically() {
    for (width, height) in [(16, 8), (40, 24), (96, 64)] {
        for quality in [30, 75, 95, 100] {
            for (name, image) in [
                ("gradient", gradient(width, height)),
                ("noisy", noisy(width, height, width * quality as u32)),
            ] {
                let jpeg = encode_esp32_like(&image, quality);
                let context = format!("{name} {width}x{height} quality {quality}");
                let decoded = decode(&jpeg, StackLookup);
                assert!(decoded.blocks.iter().all(Result::is_ok), "{context}");
                assert_lookups_agree(&jpeg, &context);
            }
        }
    }
}

#[test]
fn lookups_fail_identically_on_truncated_data() {
    let jpeg = encode_esp32_like(&noisy(48, 16, 7), 90);
    for length in 0..jpeg.len() {
        assert_lookups_agree(&jpeg[..length], &format!("truncated to {length}"));
    }
}

#[test]
fn lookups_fail_identically_on_corrupt_data() {
    let jpeg = encode_esp32_like(&noisy(64, 32, 11), 80);
    let mut random = pseudo_random_sequence(0x2468_ACE1);
    for round in 0..500 {
        let mut corrupted = jpeg.clone();
        let changes = 1 + random.next().unwrap() % 4;
        for _ in 0..changes {
            let position = random.next().unwrap() as usize % corrupted.len();
            corrupted[position] = random.next().unwrap() as u8;
        }
        assert_lookups_agree(&corrupted, &format!("round {round}"));
    }
}
