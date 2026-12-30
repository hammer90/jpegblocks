# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

`jpegblocks` is a `#![no_std]`, `#![forbid(unsafe_code)]`, allocation-free streaming JPEG decoder for ESP32 camera images. `Blocks::new(&jpeg)` parses the header, then the iterator yields one `Block` (8x8 RGB pixels plus block position) at a time in raster order. `YCbCrBlocks::new(&jpeg)` yields the same blocks as `YCbCrBlock` (8x8 luma plus the 4x8 Cb and Cr samples of the 4:2:2 image) without the RGB conversion. `DctMcus::new(&jpeg)` skips the IDCT as well and yields one `DctMcu` per 16x8 pixel MCU: the dequantized DCT coefficients of its two luma and two chroma blocks. Nothing beyond the current 16x8 MCU is ever kept in memory, so the README memory figures (~1.4 KiB decoder state, ~200 bytes per `Block`, ~136 bytes per `YCbCrBlock`, ~528 bytes per `DctMcu`) are a design constraint: don't add lookup tables, buffers or other state without a good reason. The only exception are the opt-in Huffman lookup tables (2 KiB), chosen with the `L: HuffmanLookup` type parameter of the iterators (default `NoLookup`, used by `new`; `with_lookup(jpeg, StackLookup)` keeps them inline in the decoder state, `HeapLookup` boxes them).

## Commands

```sh
cargo test                       # unit tests, integration tests and doctests
cargo test --test errors         # one test file (decode | errors | ycbcr | dct | lookup)
cargo test decodes_uniform       # tests whose name contains the filter
cargo clippy --all-targets
cargo test --features alloc                # also covers HeapLookup (run clippy with it too)
cargo run --release --example throughput --features alloc   # time per image for every lookup
```

CI (`.github/workflows/ci.yml`) runs clippy and the tests with and without `alloc`, `cargo fmt --check`, `cargo doc`, and builds the library for `riscv32imc-unknown-none-elf` to prove it is `no_std`. Warnings are errors there.

Edition 2024 with recent std APIs (`let` chains, `is_multiple_of`), so a current stable toolchain is required. There are no runtime dependencies; keep it that way. The only cargo feature, `alloc`, links the `alloc` crate (which requires a global allocator) for `HeapLookup`, whose allocation is fallible (`Vec::try_reserve_exact`) and mapped to `Error::OutOfMemory`.

## Supported input (everything else must return an `Error`, never panic)

Baseline, 8 bit, Huffman, YCbCr 4:2:2 (luma sampling 2x1, chroma 1x1) in one interleaved scan, no restart intervals, width and height multiples of 8. Corrupt or truncated data must produce an error or garbage pixels but never a panic. That's why the IDCT uses `Wrapping<i32>` and DC prediction uses saturating arithmetic, and `tests/errors.rs` fuzzes truncations and byte corruption.

## Architecture

The lookup type parameter `L` is threaded through `Tables<L>`, `Header<L>` and `McuDecoder<'a, L>`. Data flows `header` → `bitreader` → `huffman` → `decoder` → `idct` → `color` → `lib`:

- `header.rs`: `parse_header` walks the marker segments up to SOS. It validates frame/scan against the supported subset and returns `Header` with dimensions, `Tables` (quantization in zigzag order as stored in the file, DC/AC Huffman tables, per-component table selection), and the offset where entropy-coded data starts.
- `bitreader.rs`: reads the entropy-coded segment and removes stuffed `0xFF 0x00` bytes. When it hits a marker or the end of data it feeds zero bits, and only reports `UnexpectedEndOfData` once those padding bits are actually consumed.
- `lookup.rs`: the public `HuffmanLookup` marker types (`NoLookup`, `StackLookup`, `HeapLookup`) and their storage per Huffman table, `HuffmanLookup::Table: LookupTable` (`NoTable` ZST, `StackTable`, `HeapTable`). `LookupTable` is `pub` in the private module, so it can't be named outside the crate, which seals `HuffmanLookup`. Tables have 256 `u16` entries (length << 8 | value, 0 = miss) indexed by the next 8 bits.
- `huffman.rs`: canonical Huffman decoding using per-length max-code/offset arrays, `HuffmanTable<N, T: LookupTable>`. `DcTable`/`AcTable` are const-generic sizes. It tries the lookup table first; on a miss the search starts at `T::FIRST_SEARCHED_LENGTH_INDEX` (0 without lookup, so `NoLookup` compiles to the old code). Unit tests compare lookup and full search for every 16 bit input.
- `decoder.rs`: `McuDecoder` decodes one MCU = 4 blocks in the order Y0, Y1, Cb, Cr (`MCU_BLOCK_COMPONENTS`). `decode_coefficients` does the entropy decoding and dequantization of a block and hands every coefficient stored in the file to a closure. `decode` de-zigzags them and runs the IDCT into `Mcu`, `decode_dct` writes them as they come into a `DctMcu`. It also checks for the EOI marker after the last MCU.
- `idct.rs`: integer port of libjpeg's "islow" IDCT (`jidctint.c`).
- `color.rs`: converts one luma block plus the matching 4x8 left or right half of the 4:2:2 chroma blocks to RGB (fixed-point JFIF coefficients).
- `lib.rs`: the `YCbCrBlocks` iterator decodes a new MCU whenever the block column is even, then emits its two blocks, each with its half of the chroma blocks. `Blocks` wraps `YCbCrBlocks` and converts every block with `YCbCrBlock::to_rgb`. If the width is an odd number of blocks (a multiple of 8 but not 16), the right half of the last MCU in each row is decoded and discarded. EOI is verified after the final MCU even in that case. `DctMcus` has no MCU of its own: every `next` decodes one MCU straight into the `DctMcu` it returns, in zigzag order, with `DctBlock::len` set after the last coefficient that is not 0 and values clamped to `i16` (only corrupt files exceed it). With an odd number of block columns it yields the last MCU of each row as a whole (`columns()` rounds up). After the first error the iterators are fused/finished.

## Tests

Test JPEGs are generated at test time, nothing is checked in. `tests/common/mod.rs` provides `encode_esp32_like` (4:2:2 via `jpeg-encoder`), `gradient`, `decode_blocks`/`decode_ycbcr_blocks`/`decode_dct_mcus`, `rgb_to_ycbcr` (float JFIF reference), `assemble` (blocks → image), `difference`, `noisy` (gradient plus noise, for many long Huffman codes) and `split_segments`/`join_segments` for crafting malformed files. `tests/lookup.rs` checks that all lookups yield identical items and errors for valid, truncated and corrupt files. The `image` crate is the reference decoder and also produces 4:4:4 JPEGs that must be rejected.
