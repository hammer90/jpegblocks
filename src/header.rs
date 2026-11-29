use crate::huffman::{AcTable, DcTable, HuffmanTable};
use crate::lookup::HuffmanLookup;
use crate::{BLOCK_SIZE, Error};

const MARKER_PREFIX: u8 = 0xFF;
const START_OF_IMAGE: u8 = 0xD8;
const END_OF_IMAGE: u8 = 0xD9;
const BASELINE_FRAME: u8 = 0xC0;
const DEFINE_HUFFMAN_TABLE: u8 = 0xC4;
const DEFINE_ARITHMETIC_CONDITIONING: u8 = 0xCC;
const START_OF_SCAN: u8 = 0xDA;
const DEFINE_QUANTIZATION_TABLE: u8 = 0xDB;
const DEFINE_RESTART_INTERVAL: u8 = 0xDD;
const COMMENT: u8 = 0xFE;
const FIRST_APPLICATION_SEGMENT: u8 = 0xE0;
const LAST_APPLICATION_SEGMENT: u8 = 0xEF;
const LAST_FRAME_TYPE: u8 = 0xCF;

const TABLE_COUNT: usize = 2;
const COMPONENT_COUNT: usize = 3;
const LUMA_SAMPLING: (u8, u8) = (2, 1);
const CHROMA_SAMPLING: (u8, u8) = (1, 1);
const LAST_SPECTRAL_INDEX: u8 = 63;
const MAX_DC_CATEGORY: u8 = 11;
const MAX_AC_CATEGORY: u8 = 10;
const ZERO_RUN_LENGTH: u8 = 0xF0;
const END_OF_BLOCK: u8 = 0x00;

#[derive(Clone, Copy, Default)]
pub(crate) struct ComponentTables {
    pub(crate) quantization: usize,
    pub(crate) dc: usize,
    pub(crate) ac: usize,
}

/// Quantization tables are stored in zigzag order, exactly as they appear in the file.
pub(crate) struct Tables<L: HuffmanLookup> {
    pub(crate) quantization: [[u8; 64]; TABLE_COUNT],
    pub(crate) dc: [DcTable<L::Table>; TABLE_COUNT],
    pub(crate) ac: [AcTable<L::Table>; TABLE_COUNT],
    pub(crate) components: [ComponentTables; COMPONENT_COUNT],
}

impl<L: HuffmanLookup> Default for Tables<L> {
    fn default() -> Self {
        Self {
            quantization: [[0; 64]; TABLE_COUNT],
            dc: Default::default(),
            ac: Default::default(),
            components: Default::default(),
        }
    }
}

pub(crate) struct Header<L: HuffmanLookup> {
    pub(crate) width: u16,
    pub(crate) height: u16,
    pub(crate) tables: Tables<L>,
    pub(crate) entropy_data_offset: usize,
}

#[derive(Clone, Copy)]
struct FrameComponent {
    id: u8,
    quantization_table: usize,
}

struct Frame {
    width: u16,
    height: u16,
    components: [FrameComponent; COMPONENT_COUNT],
}

#[derive(Default)]
struct DefinedTables {
    quantization: [bool; TABLE_COUNT],
    dc: [bool; TABLE_COUNT],
    ac: [bool; TABLE_COUNT],
}

pub(crate) fn parse_header<L: HuffmanLookup>(data: &[u8]) -> Result<Header<L>, Error> {
    if data.get(..2) != Some(&[MARKER_PREFIX, START_OF_IMAGE]) {
        return Err(Error::NotAJpeg);
    }
    let mut position = 2;
    let mut tables = Tables::default();
    let mut defined = DefinedTables::default();
    let mut frame = None;

    loop {
        let marker = read_marker(data, &mut position)?;
        match marker {
            END_OF_IMAGE => return Err(Error::MissingScan),
            BASELINE_FRAME
            | DEFINE_HUFFMAN_TABLE
            | START_OF_SCAN
            | DEFINE_QUANTIZATION_TABLE
            | DEFINE_RESTART_INTERVAL
            | COMMENT
            | FIRST_APPLICATION_SEGMENT..=LAST_APPLICATION_SEGMENT => {}
            DEFINE_ARITHMETIC_CONDITIONING => return Err(Error::UnsupportedMarker { marker }),
            BASELINE_FRAME..=LAST_FRAME_TYPE => return Err(Error::UnsupportedFrameType { marker }),
            _ => return Err(Error::UnsupportedMarker { marker }),
        }
        let payload = read_segment(data, &mut position, marker)?;
        let mut segment = Segment { payload, marker };
        match marker {
            BASELINE_FRAME if frame.is_some() => return Err(Error::DuplicateFrameHeader),
            BASELINE_FRAME => frame = Some(parse_frame(&mut segment)?),
            DEFINE_QUANTIZATION_TABLE => {
                parse_quantization_tables(&mut segment, &mut tables, &mut defined)?
            }
            DEFINE_HUFFMAN_TABLE => parse_huffman_tables(&mut segment, &mut tables, &mut defined)?,
            DEFINE_RESTART_INTERVAL => match segment.read_u16()? {
                0 => {}
                interval => return Err(Error::UnsupportedRestartInterval { interval }),
            },
            START_OF_SCAN => {
                let frame = frame.ok_or(Error::MissingFrameHeader)?;
                tables.components = parse_scan(&mut segment, &frame, &defined)?;
                return Ok(Header {
                    width: frame.width,
                    height: frame.height,
                    tables,
                    entropy_data_offset: position,
                });
            }
            _ => continue,
        }
        segment.expect_end()?;
    }
}

fn read_marker(data: &[u8], position: &mut usize) -> Result<u8, Error> {
    match data.get(*position) {
        None => return Err(Error::UnexpectedEndOfData),
        Some(&MARKER_PREFIX) => {}
        Some(_) => return Err(Error::ExpectedMarker),
    }
    loop {
        *position += 1;
        match data.get(*position) {
            None => return Err(Error::UnexpectedEndOfData),
            Some(&MARKER_PREFIX) => continue,
            Some(&marker) => {
                *position += 1;
                return Ok(marker);
            }
        }
    }
}

fn read_segment<'a>(data: &'a [u8], position: &mut usize, marker: u8) -> Result<&'a [u8], Error> {
    let length_bytes = data
        .get(*position..*position + 2)
        .ok_or(Error::UnexpectedEndOfData)?;
    let length = usize::from(u16::from_be_bytes([length_bytes[0], length_bytes[1]]));
    if length < 2 {
        return Err(Error::InvalidSegmentLength { marker });
    }
    let payload = data
        .get(*position + 2..*position + length)
        .ok_or(Error::UnexpectedEndOfData)?;
    *position += length;
    Ok(payload)
}

struct Segment<'a> {
    payload: &'a [u8],
    marker: u8,
}

impl<'a> Segment<'a> {
    fn read_bytes(&mut self, count: usize) -> Result<&'a [u8], Error> {
        if self.payload.len() < count {
            return Err(Error::InvalidSegmentLength {
                marker: self.marker,
            });
        }
        let (bytes, rest) = self.payload.split_at(count);
        self.payload = rest;
        Ok(bytes)
    }

    fn read_u8(&mut self) -> Result<u8, Error> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, Error> {
        let bytes = self.read_bytes(2)?;
        Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
    }

    fn read_nibbles(&mut self) -> Result<(u8, u8), Error> {
        let byte = self.read_u8()?;
        Ok((byte >> 4, byte & 0x0F))
    }

    fn is_empty(&self) -> bool {
        self.payload.is_empty()
    }

    fn expect_end(&self) -> Result<(), Error> {
        if self.is_empty() {
            Ok(())
        } else {
            Err(Error::InvalidSegmentLength {
                marker: self.marker,
            })
        }
    }
}

fn table_index(id: u8) -> Result<usize, Error> {
    let index = usize::from(id);
    if index < TABLE_COUNT {
        Ok(index)
    } else {
        Err(Error::UnsupportedTableId { id })
    }
}

fn parse_frame(segment: &mut Segment<'_>) -> Result<Frame, Error> {
    let precision = segment.read_u8()?;
    if precision != 8 {
        return Err(Error::UnsupportedPrecision { bits: precision });
    }
    let height = segment.read_u16()?;
    let width = segment.read_u16()?;
    let component_count = segment.read_u8()?;
    if usize::from(component_count) != COMPONENT_COUNT {
        return Err(Error::UnsupportedComponentCount {
            count: component_count,
        });
    }

    let mut components = [FrameComponent {
        id: 0,
        quantization_table: 0,
    }; COMPONENT_COUNT];
    for (index, component) in components.iter_mut().enumerate() {
        let id = segment.read_u8()?;
        let (horizontal, vertical) = segment.read_nibbles()?;
        let expected_sampling = if index == 0 {
            LUMA_SAMPLING
        } else {
            CHROMA_SAMPLING
        };
        if (horizontal, vertical) != expected_sampling {
            return Err(Error::UnsupportedSampling {
                component: id,
                horizontal,
                vertical,
            });
        }
        let quantization_table = table_index(segment.read_u8()?)?;
        *component = FrameComponent {
            id,
            quantization_table,
        };
    }

    if width == 0
        || height == 0
        || !width.is_multiple_of(BLOCK_SIZE)
        || !height.is_multiple_of(BLOCK_SIZE)
    {
        return Err(Error::UnsupportedDimensions { width, height });
    }
    Ok(Frame {
        width,
        height,
        components,
    })
}

fn parse_quantization_tables<L: HuffmanLookup>(
    segment: &mut Segment<'_>,
    tables: &mut Tables<L>,
    defined: &mut DefinedTables,
) -> Result<(), Error> {
    while !segment.is_empty() {
        let (precision, id) = segment.read_nibbles()?;
        if precision != 0 {
            return Err(Error::UnsupportedQuantizationPrecision);
        }
        let index = table_index(id)?;
        let values = segment.read_bytes(64)?;
        if values.contains(&0) {
            return Err(Error::InvalidQuantizationTable);
        }
        tables.quantization[index].copy_from_slice(values);
        defined.quantization[index] = true;
    }
    Ok(())
}

fn parse_huffman_tables<L: HuffmanLookup>(
    segment: &mut Segment<'_>,
    tables: &mut Tables<L>,
    defined: &mut DefinedTables,
) -> Result<(), Error> {
    const DC_CLASS: u8 = 0;
    const AC_CLASS: u8 = 1;

    while !segment.is_empty() {
        let (class, id) = segment.read_nibbles()?;
        let index = table_index(id)?;
        let mut code_counts = [0; 16];
        code_counts.copy_from_slice(segment.read_bytes(16)?);
        let value_count = code_counts.iter().map(|&count| usize::from(count)).sum();
        let values = segment.read_bytes(value_count)?;
        match class {
            DC_CLASS => {
                tables.dc[index] = HuffmanTable::new(&code_counts, values, is_valid_dc_symbol)?;
                defined.dc[index] = true;
            }
            AC_CLASS => {
                tables.ac[index] = HuffmanTable::new(&code_counts, values, is_valid_ac_symbol)?;
                defined.ac[index] = true;
            }
            _ => return Err(Error::InvalidHuffmanTable),
        }
    }
    Ok(())
}

fn is_valid_dc_symbol(symbol: u8) -> bool {
    symbol <= MAX_DC_CATEGORY
}

fn is_valid_ac_symbol(symbol: u8) -> bool {
    let category = symbol & 0x0F;
    match category {
        0 => symbol == END_OF_BLOCK || symbol == ZERO_RUN_LENGTH,
        _ => category <= MAX_AC_CATEGORY,
    }
}

fn parse_scan(
    segment: &mut Segment<'_>,
    frame: &Frame,
    defined: &DefinedTables,
) -> Result<[ComponentTables; COMPONENT_COUNT], Error> {
    if usize::from(segment.read_u8()?) != COMPONENT_COUNT {
        return Err(Error::UnsupportedScan);
    }
    let mut components = [ComponentTables::default(); COMPONENT_COUNT];
    for (component, frame_component) in components.iter_mut().zip(&frame.components) {
        if segment.read_u8()? != frame_component.id {
            return Err(Error::UnsupportedScan);
        }
        let (dc_id, ac_id) = segment.read_nibbles()?;
        let (dc, ac) = (table_index(dc_id)?, table_index(ac_id)?);
        let quantization = frame_component.quantization_table;
        if !defined.quantization[quantization] {
            return Err(Error::MissingQuantizationTable {
                id: quantization as u8,
            });
        }
        if !defined.dc[dc] {
            return Err(Error::MissingHuffmanTable { id: dc_id });
        }
        if !defined.ac[ac] {
            return Err(Error::MissingHuffmanTable { id: ac_id });
        }
        *component = ComponentTables {
            quantization,
            dc,
            ac,
        };
    }

    let spectral_start = segment.read_u8()?;
    let spectral_end = segment.read_u8()?;
    let successive_approximation = segment.read_u8()?;
    if spectral_start != 0 || spectral_end != LAST_SPECTRAL_INDEX || successive_approximation != 0 {
        return Err(Error::UnsupportedScan);
    }
    segment.expect_end()?;
    Ok(components)
}
