# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

`jpegblocks` is a `#![no_std]`, `#![forbid(unsafe_code)]`, allocation-free streaming JPEG decoder for ESP32 camera images. `Blocks::new(&jpeg)` parses the header, then the iterator yields one `Block` (8x8 RGB pixels plus block position) at a time in raster order. `YCbCrBlocks::new(&jpeg)` yields the same blocks as `YCbCrBlock` (8x8 luma plus the 4x8 Cb and Cr samples of the 4:2:2 image) without the RGB conversion. `DctMcus::new(&jpeg)` skips the IDCT as well and yields one `DctMcu` per 16x8 pixel MCU: the dequantized DCT coefficients of its two luma and two chroma blocks. Nothing beyond the current 16x8 MCU is ever kept in memory, so the README memory figures (~1.4 KiB decoder state, ~200 bytes per `Block`, ~136 bytes per `YCbCrBlock`, ~528 bytes per `DctMcu`) are a design constraint: don't add lookup tables, buffers or other state without a good reason.

## Commands

```sh
cargo test                       # all integration tests + doctest
cargo test --test errors         # one test file (decode | errors | ycbcr | dct)
cargo test decodes_uniform       # tests whose name contains the filter
cargo clippy --all-targets
```

Edition 2024 with recent std APIs (`let` chains, `is_multiple_of`), so a current stable toolchain is required. There are no runtime dependencies; keep it that way.

## Supported input (everything else must return an `Error`, never panic)

Baseline, 8 bit, Huffman, YCbCr 4:2:2 (luma sampling 2x1, chroma 1x1) in one interleaved scan, no restart intervals, width and height multiples of 8. Corrupt or truncated data must produce an error or garbage pixels but never a panic. That's why the IDCT uses `Wrapping<i32>` and DC prediction uses saturating arithmetic, and `tests/errors.rs` fuzzes truncations and byte corruption.

## Architecture

Data flows `header` → `bitreader` → `huffman` → `decoder` → `idct` → `color` → `lib`:

- `header.rs`: `parse_header` walks the marker segments up to SOS. It validates frame/scan against the supported subset and returns `Header` with dimensions, `Tables` (quantization in zigzag order as stored in the file, DC/AC Huffman tables, per-component table selection), and the offset where entropy-coded data starts.
- `bitreader.rs`: reads the entropy-coded segment and removes stuffed `0xFF 0x00` bytes. When it hits a marker or the end of data it feeds zero bits, and only reports `UnexpectedEndOfData` once those padding bits are actually consumed.
- `huffman.rs`: canonical Huffman decoding using only per-length max-code/offset arrays (no lookup tables, to save memory). `DcTable`/`AcTable` are const-generic sizes.
- `decoder.rs`: `McuDecoder` decodes one MCU = 4 blocks in the order Y0, Y1, Cb, Cr (`MCU_BLOCK_COMPONENTS`). `decode_coefficients` does the entropy decoding and dequantization of a block and hands every coefficient stored in the file to a closure. `decode` de-zigzags them and runs the IDCT into `Mcu`, `decode_dct` writes them as they come into a `DctMcu`. It also checks for the EOI marker after the last MCU.
- `idct.rs`: integer port of libjpeg's "islow" IDCT (`jidctint.c`).
- `color.rs`: converts one luma block plus the matching 4x8 left or right half of the 4:2:2 chroma blocks to RGB (fixed-point JFIF coefficients).
- `lib.rs`: the `YCbCrBlocks` iterator decodes a new MCU whenever the block column is even, then emits its two blocks, each with its half of the chroma blocks. `Blocks` wraps `YCbCrBlocks` and converts every block with `YCbCrBlock::to_rgb`. If the width is an odd number of blocks (a multiple of 8 but not 16), the right half of the last MCU in each row is decoded and discarded. EOI is verified after the final MCU even in that case. `DctMcus` has no MCU of its own: every `next` decodes one MCU straight into the `DctMcu` it returns, in zigzag order, with `DctBlock::len` set after the last coefficient that is not 0 and values clamped to `i16` (only corrupt files exceed it). With an odd number of block columns it yields the last MCU of each row as a whole (`columns()` rounds up). After the first error the iterators are fused/finished.

## Tests

Test JPEGs are generated at test time, nothing is checked in (`assets/` is empty). `tests/common/mod.rs` provides `encode_esp32_like` (4:2:2 via `jpeg-encoder`), `gradient`, `decode_blocks`/`decode_ycbcr_blocks`/`decode_dct_mcus`, `rgb_to_ycbcr` (float JFIF reference), `assemble` (blocks → image), `difference`, and `split_segments`/`join_segments` for crafting malformed files. The `image` crate is the reference decoder and also produces 4:4:4 JPEGs that must be rejected.
