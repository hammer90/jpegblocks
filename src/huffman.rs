use crate::Error;
use crate::bitreader::BitReader;
use crate::lookup::{LookupTable, MAX_CODE_LENGTH};

/// Baseline 8 bit DC tables only contain the categories 0..=11.
pub(crate) type DcTable<T> = HuffmanTable<12, T>;
/// 160 run/size combinations plus end-of-block and zero-run-length.
pub(crate) type AcTable<T> = HuffmanTable<162, T>;

/// Canonical Huffman decoding table: the per-length maximum codes and value offsets, plus the
/// lookup table `T` for the short codes, which is empty for [`NoLookup`](crate::NoLookup).
pub(crate) struct HuffmanTable<const N: usize, T> {
    max_code_per_length: [i32; MAX_CODE_LENGTH],
    value_offset_per_length: [i32; MAX_CODE_LENGTH],
    values: [u8; N],
    lookup: T,
}

impl<const N: usize, T: LookupTable> Default for HuffmanTable<N, T> {
    fn default() -> Self {
        Self {
            max_code_per_length: [-1; MAX_CODE_LENGTH],
            value_offset_per_length: [0; MAX_CODE_LENGTH],
            values: [0; N],
            lookup: T::default(),
        }
    }
}

impl<const N: usize, T: LookupTable> HuffmanTable<N, T> {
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
        table.lookup = T::new(code_counts, values)?;
        Ok(table)
    }

    pub(crate) fn decode(&self, reader: &mut BitReader<'_>) -> Result<u8, Error> {
        let lookahead = reader.peek_16_bits();
        if let Some((length, value)) = self.lookup.get(lookahead) {
            reader.consume(length)?;
            return Ok(value);
        }
        self.search(reader, lookahead, T::FIRST_SEARCHED_LENGTH_INDEX)
    }

    /// Finds the code at the start of `lookahead` by comparing it with the maximum code of
    /// every length, starting with the length `first_length_index + 1`. Skipping the lengths
    /// that the lookup table covers is fine: a code of a skipped length would have been found
    /// there, and no prefix of a longer code is a shorter code.
    fn search(
        &self,
        reader: &mut BitReader<'_>,
        lookahead: u32,
        first_length_index: usize,
    ) -> Result<u8, Error> {
        for length_index in first_length_index..MAX_CODE_LENGTH {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "alloc")]
    use crate::lookup::HeapTable;
    use crate::lookup::{NoTable, StackTable};

    /// Luma AC table of JPEG Annex K, which the ESP32 camera uses as well.
    const STANDARD_AC_COUNTS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7D];

    /// Code lengths 1, 4, 8, 9, 10 and 16, with codes left unused.
    const INCOMPLETE_COUNTS: [u8; 16] = [1, 0, 0, 2, 0, 0, 0, 2, 3, 1, 0, 0, 0, 0, 0, 1];

    /// Any distinct values do, they only need to tell the codes apart.
    fn distinct_values<const N: usize>() -> [u8; N] {
        core::array::from_fn(|index| index as u8)
    }

    /// Decodes the code at the start of `bits` with and without the lookup table, returns the
    /// value and the following 16 bits to compare how many bits were consumed.
    fn decode_both<const N: usize, T: LookupTable>(
        table: &HuffmanTable<N, T>,
        bits: u16,
    ) -> [Result<(u8, u32), Error>; 2] {
        let data = [(bits >> 8) as u8, bits as u8, 0x55, 0x55, 0x55];
        let data = data.map(|byte| if byte == 0xFF { 0xFE } else { byte });
        let decode = |search_all: bool| {
            let mut reader = BitReader::new(&data, 0);
            let value = if search_all {
                let lookahead = reader.peek_16_bits();
                table.search(&mut reader, lookahead, 0)
            } else {
                table.decode(&mut reader)
            }?;
            Ok((value, reader.peek_16_bits()))
        };
        [decode(false), decode(true)]
    }

    fn assert_lookup_matches_search<const N: usize, T: LookupTable>(table: &HuffmanTable<N, T>) {
        for bits in 0..=u16::MAX {
            let [with_lookup, search] = decode_both(table, bits);
            assert_eq!(with_lookup, search, "bits {bits:016b}");
        }
    }

    fn assert_lookup_matches_search_for_all_tables<T: LookupTable>() {
        let table =
            AcTable::<T>::new(&STANDARD_AC_COUNTS, &distinct_values::<162>(), |_| true).unwrap();
        assert_lookup_matches_search(&table);
        let table =
            DcTable::<T>::new(&INCOMPLETE_COUNTS, &distinct_values::<10>(), |_| true).unwrap();
        assert_lookup_matches_search(&table);
        assert_lookup_matches_search(&DcTable::<T>::default());
    }

    #[test]
    fn stack_lookup_matches_search() {
        assert_lookup_matches_search_for_all_tables::<StackTable>();
        let table =
            AcTable::<StackTable>::new(&STANDARD_AC_COUNTS, &distinct_values::<162>(), |_| true);
        assert!(table.unwrap().lookup.get(0).is_some());
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn heap_lookup_matches_search() {
        assert_lookup_matches_search_for_all_tables::<HeapTable>();
        let table =
            AcTable::<HeapTable>::new(&STANDARD_AC_COUNTS, &distinct_values::<162>(), |_| true);
        assert!(table.unwrap().lookup.get(0).is_some());
    }

    #[test]
    fn no_lookup_searches_everything() {
        assert_lookup_matches_search_for_all_tables::<NoTable>();
    }
}
