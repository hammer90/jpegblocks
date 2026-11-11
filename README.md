# jpegblocks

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

`DctMcus` stops even earlier and skips the inverse DCT, the most expensive step of the decoding.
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
