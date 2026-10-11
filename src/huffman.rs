use crate::Error;
use crate::bitreader::BitReader;

const MAX_CODE_LENGTH: usize = 16;

/// Baseline 8 bit DC tables only contain the categories 0..=11.
pub(crate) type DcTable = HuffmanTable<12>;
/// 160 run/size combinations plus end-of-block and zero-run-length.
pub(crate) type AcTable = HuffmanTable<162>;

/// Canonical Huffman decoding table without lookup tables to keep the memory footprint small.
#[derive(Clone)]
pub(crate) struct HuffmanTable<const N: usize> {
    max_code_per_length: [i32; MAX_CODE_LENGTH],
    value_offset_per_length: [i32; MAX_CODE_LENGTH],
    values: [u8; N],
}

impl<const N: usize> Default for HuffmanTable<N> {
    fn default() -> Self {
        Self {
            max_code_per_length: [-1; MAX_CODE_LENGTH],
            value_offset_per_length: [0; MAX_CODE_LENGTH],
            values: [0; N],
        }
    }
}

impl<const N: usize> HuffmanTable<N> {
    pub(crate) fn new(
        code_counts: &[u8; MAX_CODE_LENGTH],
        values: &[u8],
        is_valid_value: impl Fn(u8) -> bool,
    ) -> Result<Self, Error> {
        if values.len() > N || !values.iter().all(|&value| is_valid_value(value)) {
            return Err(Error::InvalidHuffmanTable);
        }
        let mut table = Self::default();
        table.values[..values.len()].copy_from_slice(values);

        let mut next_code = 0i32;
        let mut value_index = 0i32;
        for (length_index, &count) in code_counts.iter().enumerate() {
            let count = i32::from(count);
            table.value_offset_per_length[length_index] = value_index - next_code;
            if count > 0 {
                table.max_code_per_length[length_index] = next_code + count - 1;
            }
            next_code += count;
            value_index += count;
            if next_code > 1 << (length_index + 1) {
                return Err(Error::InvalidHuffmanTable);
            }
            next_code <<= 1;
        }
        Ok(table)
    }

    pub(crate) fn decode(&self, reader: &mut BitReader<'_>) -> Result<u8, Error> {
        let lookahead = reader.peek_16_bits();
        for length_index in 0..MAX_CODE_LENGTH {
            let code = (lookahead >> (MAX_CODE_LENGTH - 1 - length_index)) as i32;
            if code <= self.max_code_per_length[length_index] {
                reader.consume(length_index as u32 + 1)?;
                let value_index = (code + self.value_offset_per_length[length_index]) as usize;
                return self
                    .values
                    .get(value_index)
                    .copied()
                    .ok_or(Error::CorruptEntropyData);
            }
        }
        Err(Error::CorruptEntropyData)
    }
}
