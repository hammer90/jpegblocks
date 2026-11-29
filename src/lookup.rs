//! Where the Huffman lookup tables live, if there are any: chosen with the type parameter of
//! the iterators, see [`HuffmanLookup`].

use crate::Error;

pub(crate) const MAX_CODE_LENGTH: usize = 16;
/// Codes up to this length are decoded with a single lookup, longer ones need the search
/// through the code lengths.
const LOOKUP_BITS: usize = 8;
const ENTRIES: usize = 1 << LOOKUP_BITS;

/// Indexed by the next [`LOOKUP_BITS`] bits of the data. Code length in the high byte and value
/// in the low byte, 0 for prefixes of longer codes and of invalid data, which need the search
/// through the code lengths.
type Entries = [u16; ENTRIES];

/// How the Huffman codes of the entropy coded data are decoded: the type parameter of
/// [`Blocks`](crate::Blocks), [`YCbCrBlocks`](crate::YCbCrBlocks) and
/// [`DctMcus`](crate::DctMcus).
///
/// * [`NoLookup`] (the default): no lookup tables, every code is found by comparing it with the
///   largest code of each code length.
/// * [`StackLookup`]: a lookup table per Huffman table decodes all codes up to 8 bits, nearly
///   all of them in a camera image, with a single access. 2 KiB in total, inside the iterator.
/// * `HeapLookup` (needs the `alloc` feature): the same lookup tables, allocated on the heap.
///
/// The lookup tables speed up the entropy decoding, the most expensive part of
/// [`DctMcus`](crate::DctMcus), considerably. The decoded data is the same in all cases.
///
/// The trait is sealed, it is only implemented by the types above.
pub trait HuffmanLookup {
    #[doc(hidden)]
    type Table: LookupTable;
}

/// No Huffman lookup tables, the smallest memory footprint. See [`HuffmanLookup`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoLookup;

/// Huffman lookup tables (2 KiB in total) inside the iterator, i.e. usually on the stack. See
/// [`HuffmanLookup`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StackLookup;

/// Huffman lookup tables (2 KiB in total) on the heap, the iterator only grows by four
/// pointers. They are allocated while the header is parsed, a failed allocation is reported as
/// [`Error::OutOfMemory`] instead of aborting. See [`HuffmanLookup`].
#[cfg(feature = "alloc")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeapLookup;

impl HuffmanLookup for NoLookup {
    type Table = NoTable;
}

impl HuffmanLookup for StackLookup {
    type Table = StackTable;
}

#[cfg(feature = "alloc")]
impl HuffmanLookup for HeapLookup {
    type Table = HeapTable;
}

/// The lookup table of one Huffman table. Public only to be usable as the associated type of
/// [`HuffmanLookup`], it can't be named outside of the crate, which seals that trait.
pub trait LookupTable: Default {
    /// Index of the shortest code length that is not covered by the lookup table.
    const FIRST_SEARCHED_LENGTH_INDEX: usize;

    /// `values` must hold exactly as many values as `code_counts` has codes, and the code
    /// counts must be valid.
    fn new(code_counts: &[u8; MAX_CODE_LENGTH], values: &[u8]) -> Result<Self, Error>;

    /// Length and value of the code at the start of the 16 bit `lookahead`, if the table has it.
    fn get(&self, lookahead: u32) -> Option<(u32, u8)>;
}

#[derive(Default)]
pub struct NoTable;

impl LookupTable for NoTable {
    const FIRST_SEARCHED_LENGTH_INDEX: usize = 0;

    fn new(_: &[u8; MAX_CODE_LENGTH], _: &[u8]) -> Result<Self, Error> {
        Ok(Self)
    }

    fn get(&self, _: u32) -> Option<(u32, u8)> {
        None
    }
}

pub struct StackTable(Entries);

impl Default for StackTable {
    fn default() -> Self {
        Self([0; ENTRIES])
    }
}

impl LookupTable for StackTable {
    const FIRST_SEARCHED_LENGTH_INDEX: usize = LOOKUP_BITS;

    fn new(code_counts: &[u8; MAX_CODE_LENGTH], values: &[u8]) -> Result<Self, Error> {
        let mut table = Self::default();
        fill(&mut table.0, code_counts, values);
        Ok(table)
    }

    fn get(&self, lookahead: u32) -> Option<(u32, u8)> {
        get(&self.0, lookahead)
    }
}

/// `None` only for the tables a file does not define, which are never used.
#[cfg(feature = "alloc")]
#[derive(Default)]
pub struct HeapTable(Option<alloc::boxed::Box<Entries>>);

#[cfg(feature = "alloc")]
impl LookupTable for HeapTable {
    const FIRST_SEARCHED_LENGTH_INDEX: usize = LOOKUP_BITS;

    /// Fails with [`Error::OutOfMemory`] instead of aborting like `Box::new` would.
    fn new(code_counts: &[u8; MAX_CODE_LENGTH], values: &[u8]) -> Result<Self, Error> {
        let mut entries = alloc::vec::Vec::new();
        entries
            .try_reserve_exact(ENTRIES)
            .map_err(|_| Error::OutOfMemory)?;
        entries.resize(ENTRIES, 0);
        let mut entries: alloc::boxed::Box<Entries> = entries
            .into_boxed_slice()
            .try_into()
            .map_err(|_| Error::OutOfMemory)?;
        fill(&mut entries, code_counts, values);
        Ok(Self(Some(entries)))
    }

    fn get(&self, lookahead: u32) -> Option<(u32, u8)> {
        get(self.0.as_deref()?, lookahead)
    }
}

fn fill(entries: &mut Entries, code_counts: &[u8; MAX_CODE_LENGTH], values: &[u8]) {
    let mut code = 0usize;
    let mut values = values.iter();
    for (length_index, &count) in code_counts.iter().enumerate().take(LOOKUP_BITS) {
        let length = length_index + 1;
        let unused_bits = LOOKUP_BITS - length;
        for &value in values.by_ref().take(usize::from(count)) {
            let first = code << unused_bits;
            let last = (code + 1) << unused_bits;
            let entry = ((length as u16) << 8) | u16::from(value);
            if let Some(range) = entries.get_mut(first..last) {
                range.fill(entry);
            }
            code += 1;
        }
        code <<= 1;
    }
}

fn get(entries: &Entries, lookahead: u32) -> Option<(u32, u8)> {
    let index = (lookahead >> (MAX_CODE_LENGTH - LOOKUP_BITS)) as usize;
    let entry = *entries.get(index)?;
    (entry != 0).then_some((u32::from(entry >> 8), entry as u8))
}
