use crate::Error;

const MARKER_PREFIX: u8 = 0xFF;
const STUFFED_ZERO: u8 = 0x00;

/// Reads the entropy coded segment bit by bit, removing stuffed zero bytes.
///
/// When a marker or the end of data is reached, zero bits are fed instead, but consuming
/// them is reported as [`Error::UnexpectedEndOfData`].
pub(crate) struct BitReader<'a> {
    data: &'a [u8],
    position: usize,
    buffer: u32,
    buffered_bits: u32,
    padding_bits: u32,
}

impl<'a> BitReader<'a> {
    pub(crate) fn new(data: &'a [u8], position: usize) -> Self {
        Self {
            data,
            position,
            buffer: 0,
            buffered_bits: 0,
            padding_bits: 0,
        }
    }

    pub(crate) fn peek_16_bits(&mut self) -> u32 {
        self.peek(16)
    }

    pub(crate) fn consume(&mut self, bits: u32) -> Result<(), Error> {
        if self.buffered_bits < bits + self.padding_bits {
            return Err(Error::UnexpectedEndOfData);
        }
        self.buffered_bits -= bits;
        Ok(())
    }

    /// Reads `bits` (at most 16) bits and sign-extends them as described in JPEG F.2.2.1.
    pub(crate) fn receive_extended(&mut self, bits: u8) -> Result<i32, Error> {
        if bits == 0 {
            return Ok(0);
        }
        let bits = u32::from(bits);
        let value = self.peek(bits) as i32;
        self.consume(bits)?;
        if value < 1 << (bits - 1) {
            Ok(value - (1 << bits) + 1)
        } else {
            Ok(value)
        }
    }

    /// Searches for the first marker after the entropy coded data, ignoring unread entropy bytes.
    pub(crate) fn marker_after_entropy_data(&self) -> Option<u8> {
        let mut position = self.position;
        while let Some(&byte) = self.data.get(position) {
            let next_byte = self.data.get(position + 1).copied()?;
            if byte == MARKER_PREFIX && next_byte != STUFFED_ZERO && next_byte != MARKER_PREFIX {
                return Some(next_byte);
            }
            position += 1;
        }
        None
    }

    fn peek(&mut self, bits: u32) -> u32 {
        if self.buffered_bits < bits {
            self.refill();
        }
        (self.buffer >> (self.buffered_bits - bits)) & ((1 << bits) - 1)
    }

    fn refill(&mut self) {
        while self.buffered_bits <= 24 {
            let byte = self.next_byte();
            self.buffer = (self.buffer << 8) | u32::from(byte);
            self.buffered_bits += 8;
        }
    }

    fn next_byte(&mut self) -> u8 {
        let byte = self.data.get(self.position).copied();
        let next_byte = self.data.get(self.position + 1).copied();
        match (byte, next_byte) {
            (Some(MARKER_PREFIX), Some(STUFFED_ZERO)) => {
                self.position += 2;
                MARKER_PREFIX
            }
            (Some(MARKER_PREFIX), _) | (None, _) => {
                self.padding_bits += 8;
                0
            }
            (Some(byte), _) => {
                self.position += 1;
                byte
            }
        }
    }
}
