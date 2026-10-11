//! Block-by-block JPEG decoder for microcontrollers like the ESP32.
//!
//! Only the format produced by ESP32 cameras is supported: baseline, 8 bit,
//! YCbCr with 4:2:2 chroma subsampling, no restart intervals, width and height
//! multiples of 8. Everything else is rejected with an [`Error`].
//!
//! The decoder never holds more than one MCU (16x8 pixels) of decoded samples
//! and needs no heap allocation.
//!
//! ```no_run
//! # fn feed_cnn(_: &jpegblocks::Block) {}
//! # let jpeg: &[u8] = &[];
//! let decoder = jpegblocks::BlockDecoder::new(jpeg)?;
//! for block in decoder {
//!     feed_cnn(&block?);
//! }
//! # Ok::<(), jpegblocks::Error>(())
//! ```

#![no_std]
#![forbid(unsafe_code)]

mod color;
mod error;
mod header;
mod huffman;
mod idct;
mod scan;

use core::iter::FusedIterator;

pub use error::{Error, HuffmanClass};
use scan::{Mcu, ScanDecoder};

/// One 8x8 pixel block of the image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// Horizontal block index, the left pixel column is `column * 8`.
    pub column: u16,
    /// Vertical block index, the top pixel row is `row * 8`.
    pub row: u16,
    /// True for the first block of every block row, including the very first block.
    pub starts_new_row: bool,
    /// RGB pixels in row-major order.
    pub pixels: [[u8; 3]; 64],
}

impl Block {
    pub fn x(&self) -> u16 {
        self.column * 8
    }

    pub fn y(&self) -> u16 {
        self.row * 8
    }
}

/// Iterator over all 8x8 blocks of a JPEG image in raster order.
///
/// After the first error the iterator is exhausted.
pub struct BlockDecoder<'a> {
    width: u16,
    height: u16,
    scan: ScanDecoder<'a>,
    mcu: Mcu,
    next_column: u16,
    next_row: u16,
    failed: bool,
}

impl<'a> BlockDecoder<'a> {
    /// Parses the JPEG header, the entropy coded data is decoded lazily while iterating.
    pub fn new(jpeg: &'a [u8]) -> Result<Self, Error> {
        let header = header::parse(jpeg)?;
        Ok(BlockDecoder {
            width: header.width,
            height: header.height,
            scan: ScanDecoder::new(header),
            mcu: Mcu::default(),
            next_column: 0,
            next_row: 0,
            failed: false,
        })
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    pub fn blocks_per_row(&self) -> u16 {
        self.width / 8
    }

    pub fn block_rows(&self) -> u16 {
        self.height / 8
    }

    fn remaining_blocks(&self) -> usize {
        if self.failed {
            return 0;
        }
        let total = usize::from(self.blocks_per_row()) * usize::from(self.block_rows());
        let emitted = usize::from(self.next_row) * usize::from(self.blocks_per_row())
            + usize::from(self.next_column);
        total - emitted
    }
}

impl Iterator for BlockDecoder<'_> {
    type Item = Result<Block, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed || self.next_row == self.block_rows() {
            return None;
        }
        let luma_half = usize::from(self.next_column % 2);
        if luma_half == 0
            && let Err(error) = self.scan.decode_mcu(&mut self.mcu)
        {
            self.failed = true;
            return Some(Err(error));
        }
        let block = Block {
            column: self.next_column,
            row: self.next_row,
            starts_new_row: self.next_column == 0,
            pixels: color::mcu_half_to_rgb(&self.mcu, luma_half),
        };
        self.next_column += 1;
        if self.next_column == self.blocks_per_row() {
            self.next_column = 0;
            self.next_row += 1;
        }
        Some(Ok(block))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (0, Some(self.remaining_blocks()))
    }
}

impl FusedIterator for BlockDecoder<'_> {}
