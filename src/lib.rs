//! Streaming decoder for the JPEG images produced by the ESP32 camera driver.
//!
//! [`Blocks`] iterates over the 8x8 pixel blocks of an image in raster order and converts
//! each of them to RGB. Besides the decoder state (about 1.3 KiB) only the samples of a single
//! 16x8 pixel MCU are kept in memory, the image is never decoded as a whole.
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

mod bitreader;
mod color;
mod decoder;
mod error;
mod header;
mod huffman;
mod idct;

use core::iter::FusedIterator;

use bitreader::BitReader;
use decoder::{Mcu, McuDecoder};
use header::{MCU_WIDTH, parse_header};

pub use error::Error;

pub const BLOCK_SIZE: u16 = 8;
const BLOCKS_PER_MCU: u16 = MCU_WIDTH / BLOCK_SIZE;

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

/// Iterator over all 8x8 pixel blocks of a JPEG image in raster order.
///
/// After the first error the iterator is exhausted.
pub struct Blocks<'a> {
    width: u16,
    height: u16,
    decoder: McuDecoder<'a>,
    mcu: Mcu,
    next_block: u32,
    finished: bool,
}

impl<'a> Blocks<'a> {
    /// Parses the JPEG header, the entropy coded data is decoded lazily while iterating.
    pub fn new(jpeg: &'a [u8]) -> Result<Self, Error> {
        let header = parse_header(jpeg)?;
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

    fn block_from_mcu(&self, column: u16, row: u16) -> Block {
        let mcu_half = usize::from(column % BLOCKS_PER_MCU);
        let mut block = Block {
            column,
            row,
            starts_new_row: column == 0,
            pixels: [[0; 3]; 64],
        };
        color::ycbcr_422_to_rgb(
            &self.mcu.luma[mcu_half],
            &self.mcu.blue_chroma,
            &self.mcu.red_chroma,
            mcu_half * usize::from(BLOCK_SIZE / BLOCKS_PER_MCU),
            &mut block.pixels,
        );
        block
    }
}

impl Iterator for Blocks<'_> {
    type Item = Result<Block, Error>;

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

impl FusedIterator for Blocks<'_> {}
