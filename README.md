# jpegblocks

Streaming `no_std` JPEG decoder for low powered devices like the ESP32.
It yields the 8x8 pixel blocks of an image one after another as RGB, without decoding the whole
image into memory and without any heap allocation.

```rust
for block in jpegblocks::Blocks::new(&jpeg)? {
    let block = block?;
    // block.column / block.row: position counted in blocks
    // block.x() / block.y():    position in pixels
    // block.starts_new_row:     first block after a line break
    // block.pixels:             64 RGB triples in row major order
}
```

## Memory

* Decoder state including all tables and the samples of the current 16x8 pixel MCU: ~1.4 KiB
* Each yielded `Block`: ~200 bytes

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
