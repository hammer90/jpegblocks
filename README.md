# jpegblocks

Block-by-block JPEG decoder for microcontrollers like the ESP32 (`no_std`, no heap, no `unsafe`, no SIMD).

An iterator yields every 8x8 pixel block of the image in raster order as 64 RGB triples,
together with its block column/row and whether it starts a new block row.
Only one MCU (16x8 pixels, 256 bytes of samples) is decoded at a time; the whole decoder
state is about 4.4 KB (mostly Huffman lookup tables) and lives wherever you put the
`BlockDecoder` – keep this in mind for small task stacks.

```rust
let decoder = jpegblocks::BlockDecoder::new(jpeg_bytes)?;
for block in decoder {
    let block = block?;
    // block.column, block.row, block.x(), block.y(), block.starts_new_row
    // block.pixels: [[u8; 3]; 64], row-major RGB
}
```

## Supported input

Only what ESP32 cameras produce; everything else is rejected with an `Error` (never a panic):

- baseline sequential DCT (SOF0), 8 bit precision
- 3 components YCbCr with 4:2:2 subsampling (Y 2x1, Cb 1x1, Cr 1x1), one interleaved scan
- no restart intervals
- width and height multiples of 8

Chroma is upsampled by duplicating each chroma sample horizontally, so no neighboring
MCU is needed. Compared to full decoders with "fancy" upsampling, pixels differ by
less than 0.1 on average.

## Tests

`cargo test` generates its test images at runtime (`jpeg-encoder` for 4:2:2 images,
`image` as reference decoder and for 4:4:4 images). Camera images placed in `assets/`
(not checked in) are additionally compared against the reference decoder.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in this crate by you, as defined in the Apache-2.0 license, shall be dual
licensed as above, without any additional terms or conditions.
