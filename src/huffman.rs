use crate::error::Error;

const LOOKUP_BITS: u32 = 8;
const MAX_CODE_LENGTH: usize = 16;

/// Canonical Huffman table with a lookup table for codes of up to 8 bits
/// and the classic `maxcode`/`valoffset` search for longer codes.
#[derive(Clone)]
pub(crate) struct HuffmanTable {
    lookup: [u16; 1 << LOOKUP_BITS],
    max_code: [i32; MAX_CODE_LENGTH + 1],
    value_offset: [i32; MAX_CODE_LENGTH + 1],
    values: [u8; 256],
}

impl Default for HuffmanTable {
    fn default() -> Self {
        HuffmanTable {
            lookup: [0; 1 << LOOKUP_BITS],
            max_code: [-1; MAX_CODE_LENGTH + 1],
            value_offset: [0; MAX_CODE_LENGTH + 1],
            values: [0; 256],
        }
    }
}

impl HuffmanTable {
    pub(crate) fn new(code_counts: &[u8; MAX_CODE_LENGTH], values: &[u8]) -> Result<Self, Error> {
        let mut table = HuffmanTable::default();
        let symbol_count: usize = code_counts.iter().map(|&count| usize::from(count)).sum();
        if symbol_count != values.len() || symbol_count > table.values.len() {
            return Err(Error::InvalidHuffmanTable);
        }
        table.values[..values.len()].copy_from_slice(values);

        let mut code: i32 = 0;
        let mut symbol_index: i32 = 0;
        for length in 1..=MAX_CODE_LENGTH {
            let count = i32::from(code_counts[length - 1]);
            table.value_offset[length] = symbol_index - code;
            for _ in 0..count {
                if code >= (1 << length) {
                    return Err(Error::InvalidHuffmanTable);
                }
                if length as u32 <= LOOKUP_BITS {
                    let entry = ((length as u16) << 8) | u16::from(values[symbol_index as usize]);
                    let first = (code as usize) << (LOOKUP_BITS as usize - length);
                    let span = 1 << (LOOKUP_BITS as usize - length);
                    table.lookup[first..first + span].fill(entry);
                }
                code += 1;
                symbol_index += 1;
            }
            if count > 0 {
                table.max_code[length] = code - 1;
            }
            code <<= 1;
        }
        Ok(table)
    }

    pub(crate) fn decode(&self, bits: &mut BitReader<'_>) -> Result<u8, Error> {
        let peeked = bits.peek16();
        let entry = self.lookup[(peeked >> (16 - LOOKUP_BITS)) as usize];
        if entry != 0 {
            bits.consume(u32::from(entry >> 8));
            return Ok(entry as u8);
        }
        for length in LOOKUP_BITS as usize + 1..=MAX_CODE_LENGTH {
            let code = (peeked >> (MAX_CODE_LENGTH - length)) as i32;
            if code <= self.max_code[length] {
                bits.consume(length as u32);
                let index = (code + self.value_offset[length]) as usize;
                return self
                    .values
                    .get(index)
                    .copied()
                    .ok_or(Error::InvalidHuffmanCode);
            }
        }
        Err(Error::InvalidHuffmanCode)
    }
}

/// MSB-first bit reader over entropy coded data which removes byte stuffing
/// and feeds zero bits once a marker or the end of the data is reached.
pub(crate) struct BitReader<'a> {
    data: &'a [u8],
    position: usize,
    buffer: u32,
    buffered_bits: u32,
    padding_bits: u32,
}

impl<'a> BitReader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        BitReader {
            data,
            position: 0,
            buffer: 0,
            buffered_bits: 0,
            padding_bits: 0,
        }
    }

    pub(crate) fn peek16(&mut self) -> u32 {
        self.refill();
        self.buffer >> 16
    }

    pub(crate) fn consume(&mut self, count: u32) {
        self.buffer <<= count;
        self.buffered_bits -= count;
    }

    pub(crate) fn read(&mut self, count: u32) -> u32 {
        if count == 0 {
            return 0;
        }
        self.refill();
        let value = self.buffer >> (32 - count);
        self.consume(count);
        value
    }

    /// True once bits beyond the end of the entropy coded data were consumed.
    pub(crate) fn is_overrun(&self) -> bool {
        self.buffered_bits < self.padding_bits
    }

    fn refill(&mut self) {
        while self.buffered_bits <= 24 {
            let byte = self.next_byte();
            self.buffer |= u32::from(byte) << (24 - self.buffered_bits);
            self.buffered_bits += 8;
        }
    }

    fn next_byte(&mut self) -> u8 {
        match self.data.get(self.position..) {
            Some([0xFF, 0x00, ..]) => {
                self.position += 2;
                0xFF
            }
            Some([0xFF, ..]) | Some([]) | None => {
                self.padding_bits += 8;
                0
            }
            Some([byte, ..]) => {
                self.position += 1;
                *byte
            }
        }
    }
}
