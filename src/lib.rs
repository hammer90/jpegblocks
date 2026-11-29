//! Streaming decoder for the JPEG images produced by the ESP32 camera driver.
//!
//! [`Blocks`] iterates over the 8x8 pixel blocks of an image in raster order and converts
//! each of them to RGB. [`YCbCrBlocks`] yields the same blocks without the conversion, as the
//! luma and the horizontally subsampled chroma samples stored in the JPEG. [`DctMcus`] stops
//! even earlier: it yields the DCT coefficients of one 16x8 pixel MCU after another, without
//! the inverse DCT that would turn them into samples. Besides the decoder state (about
//! 1.4 KiB) only the samples or coefficients of a single MCU are kept in memory, the image is
//! never decoded as a whole.
//!
//! # Huffman lookup tables
//!
//! `new` decodes the Huffman codes without lookup tables to save memory. `with_lookup` takes
//! one of the [`HuffmanLookup`] types to add lookup tables (2 KiB in total) that speed up the
//! entropy decoding, the most expensive part of [`DctMcus`], considerably:
//!
//! ```no_run
//! # fn main() -> Result<(), jpegblocks::Error> {
//! # let jpeg: &[u8] = &[];
//! use jpegblocks::{DctMcus, StackLookup};
//!
//! // DctMcus<'_, StackLookup>: the lookup tables are part of the iterator.
//! for mcu in DctMcus::with_lookup(jpeg, StackLookup)? {
//!     let mcu = mcu?;
//! }
//! # Ok(())
//! # }
//! ```
//!
//! `HeapLookup` allocates the lookup tables on the heap instead, it needs the `alloc` feature
//! and a global allocator.
//!
//! Only the JPEG flavour of the ESP32 camera is supported: baseline, 8 bit, YCbCr 4:2:2,
//! no restart intervals, width and height multiples of 8.
//! Everything else is rejected with an [`Error`].
//!
//! ```no_run
//! # fn feed_into_cnn(_: &jpegblocks::Block) {}
//! # fn main() -> Result<(), jpegblocks::Error> {
//! # let jpeg: &[u8] = &[];
//! for block in jpegblocks::Blocks::new(jpeg)? {
//!     let block = block?;
//!     feed_into_cnn(&block);
//! }
//! # Ok(())
//! # }
//! ```

#![no_std]
#![forbid(unsafe_code)]

#[cfg(feature = "alloc")]
extern crate alloc;

mod bitreader;
mod color;
mod decoder;
mod error;
mod header;
mod huffman;
mod idct;
mod lookup;

use core::iter::FusedIterator;

use bitreader::BitReader;
use decoder::{Mcu, McuDecoder, ZIGZAG_TO_NATURAL};
use header::parse_header;

pub use error::Error;
#[cfg(feature = "alloc")]
pub use lookup::HeapLookup;
pub use lookup::{HuffmanLookup, NoLookup, StackLookup};

pub const BLOCK_SIZE: u16 = 8;
/// Width of an MCU in pixels, its height is [`BLOCK_SIZE`]: 4:2:2 interleaves two luma blocks
/// with one block of each chroma channel.
pub const MCU_WIDTH: u16 = 2 * BLOCK_SIZE;
/// Number of coefficients of a [`DctBlock`].
pub const BLOCK_COEFFICIENTS: usize = (BLOCK_SIZE * BLOCK_SIZE) as usize;
/// Width of the chroma part of a [`YCbCrBlock`]: 4:2:2 has half the horizontal resolution.
pub const CHROMA_BLOCK_WIDTH: u16 = BLOCK_SIZE / 2;
const BLOCKS_PER_MCU: u16 = MCU_WIDTH / BLOCK_SIZE;
const CHROMA_SAMPLES: usize = (BLOCK_SIZE * CHROMA_BLOCK_WIDTH) as usize;

/// One 8x8 pixel block of the image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// Horizontal index of the block, counted in blocks.
    pub column: u16,
    /// Vertical index of the block, counted in blocks.
    pub row: u16,
    /// Set for the first block of every block row, i.e. a line break happened before it.
    pub starts_new_row: bool,
    /// RGB pixels in row major order.
    pub pixels: [[u8; 3]; 64],
}

impl Block {
    /// Horizontal pixel position of the top left corner.
    pub fn x(&self) -> u16 {
        self.column * BLOCK_SIZE
    }

    /// Vertical pixel position of the top left corner.
    pub fn y(&self) -> u16 {
        self.row * BLOCK_SIZE
    }
}

/// One 8x8 pixel block of the image as stored in the JPEG: JFIF YCbCr with 4:2:2 chroma
/// subsampling, so there are 8x8 luma samples but only 4x8 samples of each chroma channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YCbCrBlock {
    /// Horizontal index of the block, counted in blocks.
    pub column: u16,
    /// Vertical index of the block, counted in blocks.
    pub row: u16,
    /// Set for the first block of every block row, i.e. a line break happened before it.
    pub starts_new_row: bool,
    /// Luma (Y) of the 8x8 pixels in row major order.
    pub luma: [u8; 64],
    /// Blue difference chroma (Cb), 8 rows of 4 samples in row major order. Sample
    /// `row * 4 + column` belongs to the two pixels `row * 8 + 2 * column` and the one right of it.
    pub blue_chroma: [u8; CHROMA_SAMPLES],
    /// Red difference chroma (Cr), same layout as `blue_chroma`.
    pub red_chroma: [u8; CHROMA_SAMPLES],
}

impl YCbCrBlock {
    /// Horizontal pixel position of the top left corner.
    pub fn x(&self) -> u16 {
        self.column * BLOCK_SIZE
    }

    /// Vertical pixel position of the top left corner.
    pub fn y(&self) -> u16 {
        self.row * BLOCK_SIZE
    }

    /// Converts to RGB, exactly like [`Blocks`] does: every chroma sample is used for both of
    /// its pixels.
    pub fn to_rgb(&self) -> Block {
        let mut block = Block {
            column: self.column,
            row: self.row,
            starts_new_row: self.starts_new_row,
            pixels: [[0; 3]; 64],
        };
        color::ycbcr_422_to_rgb(
            &self.luma,
            &self.blue_chroma,
            &self.red_chroma,
            &mut block.pixels,
        );
        block
    }
}

/// Iterator over all 8x8 pixel blocks of a JPEG image in raster order, converted to RGB.
///
/// `L` chooses the Huffman lookup tables, see [`HuffmanLookup`].
///
/// After the first error the iterator is exhausted.
pub struct Blocks<'a, L: HuffmanLookup = NoLookup> {
    blocks: YCbCrBlocks<'a, L>,
}

impl<'a> Blocks<'a> {
    /// Parses the JPEG header, the entropy coded data is decoded lazily while iterating.
    /// Without Huffman lookup tables, see [`Blocks::with_lookup`] for those.
    pub fn new(jpeg: &'a [u8]) -> Result<Self, Error> {
        Self::with_lookup(jpeg, NoLookup)
    }
}

impl<'a, L: HuffmanLookup> Blocks<'a, L> {
    /// Like [`Blocks::new`], with the Huffman lookup tables chosen by `lookup`, e.g.
    /// [`StackLookup`].
    pub fn with_lookup(jpeg: &'a [u8], lookup: L) -> Result<Self, Error> {
        Ok(Self {
            blocks: YCbCrBlocks::with_lookup(jpeg, lookup)?,
        })
    }

    pub fn width(&self) -> u16 {
        self.blocks.width()
    }

    pub fn height(&self) -> u16 {
        self.blocks.height()
    }

    /// Number of blocks per block row.
    pub fn columns(&self) -> u16 {
        self.blocks.columns()
    }

    /// Number of block rows.
    pub fn rows(&self) -> u16 {
        self.blocks.rows()
    }
}

impl<L: HuffmanLookup> Iterator for Blocks<'_, L> {
    type Item = Result<Block, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        let block = self.blocks.next()?;
        Some(block.map(|block| block.to_rgb()))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.blocks.size_hint()
    }
}

impl<L: HuffmanLookup> FusedIterator for Blocks<'_, L> {}

/// Iterator over all 8x8 pixel blocks of a JPEG image in raster order, in the YCbCr 4:2:2 color
/// space of the JPEG. Saves the RGB conversion, e.g. for a model working on YCbCr directly.
///
/// `L` chooses the Huffman lookup tables, see [`HuffmanLookup`].
///
/// After the first error the iterator is exhausted.
pub struct YCbCrBlocks<'a, L: HuffmanLookup = NoLookup> {
    width: u16,
    height: u16,
    decoder: McuDecoder<'a, L>,
    mcu: Mcu,
    next_block: u32,
    finished: bool,
}

impl<'a> YCbCrBlocks<'a> {
    /// Parses the JPEG header, the entropy coded data is decoded lazily while iterating.
    /// Without Huffman lookup tables, see [`YCbCrBlocks::with_lookup`] for those.
    pub fn new(jpeg: &'a [u8]) -> Result<Self, Error> {
        Self::with_lookup(jpeg, NoLookup)
    }
}

impl<'a, L: HuffmanLookup> YCbCrBlocks<'a, L> {
    /// Like [`YCbCrBlocks::new`], with the Huffman lookup tables chosen by `lookup`, e.g.
    /// [`StackLookup`].
    pub fn with_lookup(jpeg: &'a [u8], _lookup: L) -> Result<Self, Error> {
        let header = parse_header::<L>(jpeg)?;
        let reader = BitReader::new(jpeg, header.entropy_data_offset);
        Ok(Self {
            width: header.width,
            height: header.height,
            decoder: McuDecoder::new(header.tables, reader),
            mcu: Mcu::new(),
            next_block: 0,
            finished: false,
        })
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    /// Number of blocks per block row.
    pub fn columns(&self) -> u16 {
        self.width / BLOCK_SIZE
    }

    /// Number of block rows.
    pub fn rows(&self) -> u16 {
        self.height / BLOCK_SIZE
    }

    fn block_count(&self) -> u32 {
        u32::from(self.columns()) * u32::from(self.rows())
    }

    fn decode_mcu_starting_at(&mut self, column: u16, row: u16) -> Result<(), Error> {
        self.decoder.decode(&mut self.mcu)?;
        let is_last_mcu = row + 1 == self.rows() && column + BLOCKS_PER_MCU >= self.columns();
        if is_last_mcu {
            self.decoder.expect_end_of_image()?;
        }
        Ok(())
    }

    fn block_position(&self, block_index: u32) -> (u16, u16) {
        let columns = u32::from(self.columns());
        (
            (block_index % columns) as u16,
            (block_index / columns) as u16,
        )
    }

    fn block_from_mcu(&self, column: u16, row: u16) -> YCbCrBlock {
        let mcu_half = usize::from(column % BLOCKS_PER_MCU);
        let chroma_column_offset = mcu_half * usize::from(CHROMA_BLOCK_WIDTH);
        YCbCrBlock {
            column,
            row,
            starts_new_row: column == 0,
            luma: self.mcu.luma[mcu_half],
            blue_chroma: chroma_half(&self.mcu.blue_chroma, chroma_column_offset),
            red_chroma: chroma_half(&self.mcu.red_chroma, chroma_column_offset),
        }
    }
}

/// The left or right 4x8 half of an 8x8 chroma block.
fn chroma_half(chroma: &[u8; 64], column_offset: usize) -> [u8; CHROMA_SAMPLES] {
    let width = usize::from(CHROMA_BLOCK_WIDTH);
    let block_size = usize::from(BLOCK_SIZE);
    let mut half = [0; CHROMA_SAMPLES];
    for (row, samples) in half.chunks_exact_mut(width).enumerate() {
        let start = row * block_size + column_offset;
        samples.copy_from_slice(&chroma[start..start + width]);
    }
    half
}

impl<L: HuffmanLookup> Iterator for YCbCrBlocks<'_, L> {
    type Item = Result<YCbCrBlock, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.finished || self.next_block >= self.block_count() {
            self.finished = true;
            return None;
        }
        let (column, row) = self.block_position(self.next_block);
        let starts_new_mcu = column.is_multiple_of(BLOCKS_PER_MCU);
        if starts_new_mcu && let Err(error) = self.decode_mcu_starting_at(column, row) {
            self.finished = true;
            return Some(Err(error));
        }
        let block = self.block_from_mcu(column, row);
        self.next_block += 1;
        Some(Ok(block))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        if self.finished {
            return (0, Some(0));
        }
        let remaining = (self.block_count() - self.next_block) as usize;
        (0, Some(remaining))
    }
}

impl<L: HuffmanLookup> FusedIterator for YCbCrBlocks<'_, L> {}

/// The DCT coefficients of one 8x8 block of samples, dequantized: an inverse DCT plus 128
/// gives the samples.
///
/// The DCT of JPEG is orthonormal: the first coefficient (DC) is 8 times the mean of the
/// samples minus 128, and the squares of all coefficients sum up to the squares of the samples
/// minus 128 (before the samples are rounded and limited to `0..=255`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DctBlock {
    /// In zigzag order, as stored in the JPEG: sorted roughly from low to high frequencies,
    /// starting with the DC coefficient. See [`DctBlock::to_natural`] for the frequencies.
    /// Values out of range, which only corrupt files have, are limited to those of an `i16`.
    pub coefficients: [i16; BLOCK_COEFFICIENTS],
    /// Number of coefficients up to the last one that is not 0: `coefficients[len..]` are all
    /// 0. Mostly small, as the high frequencies are quantized away, so there is no need to
    /// look at all 64 coefficients.
    pub len: u8,
}

impl DctBlock {
    /// All coefficients 0: a block of samples that are all 128.
    pub const ZERO: Self = Self {
        coefficients: [0; BLOCK_COEFFICIENTS],
        len: 0,
    };

    /// The coefficients in row major order: index `vertical * 8 + horizontal` holds the
    /// coefficient for these frequencies, each `0..8`.
    pub fn to_natural(&self) -> [i16; BLOCK_COEFFICIENTS] {
        let mut natural = [0; BLOCK_COEFFICIENTS];
        for (&coefficient, &index) in self.coefficients.iter().zip(&ZIGZAG_TO_NATURAL) {
            natural[index] = coefficient;
        }
        natural
    }

    /// Stores a coefficient the decoder found in the file. They come with ascending indices.
    pub(crate) fn set(&mut self, zigzag_index: usize, value: i32) {
        if value != 0 {
            self.coefficients[zigzag_index] =
                value.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
            self.len = zigzag_index as u8 + 1;
        }
    }
}

/// One MCU of the image as stored in the JPEG: the DCT coefficients of the 16x8 pixels, i.e.
/// of two luma blocks and, as 4:2:2 has half the horizontal chroma resolution, of one block
/// per chroma channel covering the same pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DctMcu {
    /// Horizontal index of the MCU, counted in MCUs.
    pub column: u16,
    /// Vertical index of the MCU, counted in MCUs.
    pub row: u16,
    /// Set for the first MCU of every row, i.e. a line break happened before it.
    pub starts_new_row: bool,
    /// Luma (Y) of the left and of the right 8x8 pixels.
    pub luma: [DctBlock; 2],
    /// Blue difference chroma (Cb) of all 16x8 pixels: 8x8 samples, each one shared by two
    /// horizontally adjacent pixels.
    pub blue_chroma: DctBlock,
    /// Red difference chroma (Cr), like `blue_chroma`.
    pub red_chroma: DctBlock,
}

impl DctMcu {
    /// Horizontal pixel position of the top left corner.
    pub fn x(&self) -> u16 {
        self.column * MCU_WIDTH
    }

    /// Vertical pixel position of the top left corner.
    pub fn y(&self) -> u16 {
        self.row * BLOCK_SIZE
    }

    /// The four blocks in the order of the file: left luma, right luma, Cb, Cr.
    pub fn blocks(&self) -> [&DctBlock; 4] {
        let [left, right] = &self.luma;
        [left, right, &self.blue_chroma, &self.red_chroma]
    }

    /// The block with this index in the order of [`DctMcu::blocks`].
    pub(crate) fn block_mut(&mut self, index: usize) -> &mut DctBlock {
        match index {
            0 | 1 => &mut self.luma[index],
            2 => &mut self.blue_chroma,
            _ => &mut self.red_chroma,
        }
    }
}

/// Iterator over all MCUs of a JPEG image in raster order, as dequantized DCT coefficients.
/// Saves the inverse DCT, e.g. for a model working on the coefficients directly.
///
/// If the width is no multiple of [`MCU_WIDTH`], the last MCU of every row reaches 8 pixels
/// beyond the image. It is yielded as a whole anyway: the coefficients of its chroma blocks
/// can't be split, and its right luma block holds whatever the encoder padded the image with.
///
/// `L` chooses the Huffman lookup tables, see [`HuffmanLookup`].
///
/// After the first error the iterator is exhausted.
pub struct DctMcus<'a, L: HuffmanLookup = NoLookup> {
    width: u16,
    height: u16,
    decoder: McuDecoder<'a, L>,
    next_mcu: u32,
    finished: bool,
}

impl<'a> DctMcus<'a> {
    /// Parses the JPEG header, the entropy coded data is decoded lazily while iterating.
    /// Without Huffman lookup tables, see [`DctMcus::with_lookup`] for those.
    pub fn new(jpeg: &'a [u8]) -> Result<Self, Error> {
        Self::with_lookup(jpeg, NoLookup)
    }
}

impl<'a, L: HuffmanLookup> DctMcus<'a, L> {
    /// Like [`DctMcus::new`], with the Huffman lookup tables chosen by `lookup`, e.g.
    /// [`StackLookup`].
    pub fn with_lookup(jpeg: &'a [u8], _lookup: L) -> Result<Self, Error> {
        let header = parse_header::<L>(jpeg)?;
        let reader = BitReader::new(jpeg, header.entropy_data_offset);
        Ok(Self {
            width: header.width,
            height: header.height,
            decoder: McuDecoder::new(header.tables, reader),
            next_mcu: 0,
            finished: false,
        })
    }

    /// Width of the image in pixels.
    pub fn width(&self) -> u16 {
        self.width
    }

    /// Height of the image in pixels.
    pub fn height(&self) -> u16 {
        self.height
    }

    /// Number of MCUs per row, including a last one that is only half inside the image.
    pub fn columns(&self) -> u16 {
        self.width.div_ceil(MCU_WIDTH)
    }

    /// Number of MCU rows.
    pub fn rows(&self) -> u16 {
        self.height / BLOCK_SIZE
    }

    fn mcu_count(&self) -> u32 {
        u32::from(self.columns()) * u32::from(self.rows())
    }

    fn decode_mcu(&mut self, index: u32) -> Result<DctMcu, Error> {
        let columns = u32::from(self.columns());
        let column = (index % columns) as u16;
        let mut mcu = DctMcu {
            column,
            row: (index / columns) as u16,
            starts_new_row: column == 0,
            luma: [DctBlock::ZERO; 2],
            blue_chroma: DctBlock::ZERO,
            red_chroma: DctBlock::ZERO,
        };
        self.decoder.decode_dct(&mut mcu)?;
        if index + 1 == self.mcu_count() {
            self.decoder.expect_end_of_image()?;
        }
        Ok(mcu)
    }
}

impl<L: HuffmanLookup> Iterator for DctMcus<'_, L> {
    type Item = Result<DctMcu, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.finished || self.next_mcu >= self.mcu_count() {
            self.finished = true;
            return None;
        }
        let mcu = self.decode_mcu(self.next_mcu);
        self.next_mcu += 1;
        self.finished = mcu.is_err();
        Some(mcu)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        if self.finished {
            return (0, Some(0));
        }
        let remaining = (self.mcu_count() - self.next_mcu) as usize;
        (0, Some(remaining))
    }
}

impl<L: HuffmanLookup> FusedIterator for DctMcus<'_, L> {}
