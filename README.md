# jpegblocks

[![CI](https://github.com/hammer90/jpegblocks/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hammer90/jpegblocks/actions/workflows/ci.yml)

Streaming `no_std` JPEG decoder for low powered devices like the ESP32.
It yields the 8x8 pixel blocks of an image one after another as RGB, without decoding the whole
image into memory and without any heap allocation. The blocks are also available as YCbCr, or,
per 16x8 pixel MCU, as the DCT coefficients stored in the JPEG.

```rust
for block in jpegblocks::Blocks::new(&jpeg)? {
    let block = block?;
    // block.column / block.row: position counted in blocks
    // block.x() / block.y():    position in pixels
    // block.starts_new_row:     first block after a line break
    // block.pixels:             64 RGB triples in row major order
}
```

`YCbCrBlocks` yields the same blocks without the RGB conversion, in the YCbCr 4:2:2 color space
the JPEG stores, e.g. for a CNN working directly on it:

```rust
for block in jpegblocks::YCbCrBlocks::new(&jpeg)? {
    let block = block?;
    // block.luma:        8x8 Y samples in row major order
    // block.blue_chroma: 4x8 Cb samples (4 per row), each one shared by two adjacent pixels
    // block.red_chroma:  4x8 Cr samples, same layout
    // block.to_rgb():    the Block that Blocks yields
}
```

`DctMcus` stops even earlier and skips the inverse DCT, one of the expensive steps of the decoding.
It yields the dequantized DCT coefficients of one MCU (16x8 pixels) after another, e.g. for a CNN
that learned to work on the frequencies:

```rust
for mcu in jpegblocks::DctMcus::new(&jpeg)? {
    let mcu = mcu?;
    // mcu.column / mcu.row: position counted in MCUs
    // mcu.x() / mcu.y():    position in pixels
    // mcu.luma:             the Y blocks of the left and the right 8x8 pixels
    // mcu.blue_chroma:      the Cb block, 8x8 samples for all 16x8 pixels
    // mcu.red_chroma:       the Cr block, same layout
    // mcu.blocks():         all four of them: left Y, right Y, Cb, Cr
    for block in mcu.blocks() {
        // block.coefficients: 64 coefficients in zigzag order, the first is 8 * (mean - 128)
        // block.len:          all coefficients from this index on are 0
        // block.to_natural(): the coefficients at index vertical * 8 + horizontal frequency
    }
}
```

* The coefficients are dequantized, so they don't depend on the quality the JPEG was written
  with (besides its rounding): an inverse DCT plus 128 gives the samples of `YCbCrBlocks`.
* They stay in the zigzag order of the file, which sorts them roughly from low to high
  frequencies. After the quantization only a few of the first ones are left in most blocks,
  `len` tells how many, so a consumer does not have to look at all 64.
* An MCU can't be split into its two 8x8 pixel blocks, as the chroma blocks cover both. If the
  width of the image is a multiple of 8 but not of 16, the last MCU of every row reaches 8 pixels
  beyond the image and is yielded as a whole anyway: its right luma block holds whatever the
  encoder padded the image with.

## Memory

* Decoder state including all tables and the samples of the current 16x8 pixel MCU: ~1.4 KiB,
  for `DctMcus`, which does not keep an MCU, ~1.1 KiB
* Each yielded `Block`: ~200 bytes, each `YCbCrBlock`: ~136 bytes, each `DctMcu`: ~528 bytes
* Optional Huffman lookup tables: 2 KiB more, see below

## Lookup tables

`new` decodes the Huffman codes by comparing them with the largest code of every code length,
which needs no lookup tables. `with_lookup` adds a lookup table to each of the four Huffman tables,
which decodes all codes up to 8 bits (nearly all of them in a camera image) with a single access.
It costs 2 KiB in total (4 x 256 entries of 2 bytes) and is built once per image when the header
is parsed. The lookup is a type parameter of the iterators, so the choice is explicit and costs
nothing at runtime:

| Lookup                 | Where the 2 KiB live                                  | Iterator type             |
|------------------------|-------------------------------------------------------|---------------------------|
| `NoLookup` (`new`)     | no lookup tables                                      | `Blocks<'_>`              |
| `StackLookup`          | inside the iterator, so usually on the stack          | `Blocks<'_, StackLookup>` |
| `HeapLookup` (`alloc`) | on the heap, the iterator only grows by four pointers | `Blocks<'_, HeapLookup>`  |

```rust
use jpegblocks::{DctMcus, StackLookup};

for mcu in DctMcus::with_lookup(&jpeg, StackLookup)? {
    let mcu = mcu?;
}
```

`HeapLookup` needs the `alloc` feature, as linking the `alloc` crate requires a global allocator:

```toml
jpegblocks = { git = "https://github.com/hammer90/jpegblocks", features = ["alloc"] }
```

A failed allocation is reported as `Error::OutOfMemory` by `with_lookup` instead of aborting.
`HeapLookup` suits small task stacks, e.g. the 3.5 KiB default of the ESP-IDF main task, where
2 KiB more in the iterator (and its moves while it is constructed) may not fit.

The `throughput` example compares all of them on the machine it runs on:

```sh
cargo run --release --example throughput --features alloc
```

On a desktop x86 CPU the lookup tables speed up a 640x480 image with plenty of detail by roughly
20% for `Blocks` and 25-30% for `DctMcus`, both lookups alike. The gain on an ESP32 is not
measured yet.

## Supported images

Only what the ESP32 camera produces, everything else is rejected with an `Error`:

* baseline JPEG, 8 bit precision, Huffman coding
* YCbCr with 4:2:2 chroma subsampling in one interleaved scan
* no restart intervals
* width and height multiples of 8, so portrait formats like 1080x1920 work as well

## Tests

The integration tests generate their JPEGs at test run time. The `image` crate can only encode
4:4:4 JPEGs, so the ESP32 like 4:2:2 images are generated with `jpeg-encoder`, while `image` serves
as reference decoder and produces images which must be rejected.
