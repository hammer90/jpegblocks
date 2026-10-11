use crate::error::{Error, HuffmanClass};
use crate::huffman::HuffmanTable;

const SOF_BASELINE: u8 = 0xC0;
const DHT: u8 = 0xC4;
const DAC: u8 = 0xCC;
const SOI: u8 = 0xD8;
const EOI: u8 = 0xD9;
const SOS: u8 = 0xDA;
const DQT: u8 = 0xDB;
const DRI: u8 = 0xDD;
const COM: u8 = 0xFE;

const COMPONENT_COUNT: usize = 3;
const LUMA_SAMPLING: (u8, u8) = (2, 1);
const CHROMA_SAMPLING: (u8, u8) = (1, 1);

pub(crate) type QuantizationTable = [u16; 64];

pub(crate) struct ComponentTables {
    pub(crate) quantization: QuantizationTable,
    pub(crate) dc_table: usize,
    pub(crate) ac_table: usize,
}

pub(crate) struct Header<'a> {
    pub(crate) width: u16,
    pub(crate) height: u16,
    pub(crate) components: [ComponentTables; COMPONENT_COUNT],
    pub(crate) dc_tables: [HuffmanTable; 2],
    pub(crate) ac_tables: [HuffmanTable; 2],
    pub(crate) scan_data: &'a [u8],
}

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
struct Tables {
    quantization: [Option<QuantizationTable>; 4],
    dc: [Option<HuffmanTable>; 2],
    ac: [Option<HuffmanTable>; 2],
}

pub(crate) fn parse(data: &[u8]) -> Result<Header<'_>, Error> {
    if !data.starts_with(&[0xFF, SOI]) {
        return Err(Error::NotAJpeg);
    }
    let mut position = 2;
    let mut tables = Tables::default();
    let mut frame = None;
    loop {
        let marker = read_marker(data, &mut position)?;
        match marker {
            EOI => return Err(Error::UnexpectedEndOfHeader),
            0x01 | SOI | 0xD0..=0xD7 => return Err(Error::UnexpectedMarker { marker }),
            _ => {}
        }
        let segment = read_segment(data, &mut position, marker)?;
        match marker {
            SOF_BASELINE if frame.is_none() => frame = Some(parse_frame(segment)?),
            0xC1..=0xCF if marker != DHT && marker != DAC => {
                return Err(Error::UnsupportedProcess { marker });
            }
            DAC => return Err(Error::UnsupportedProcess { marker }),
            DHT => parse_huffman_tables(segment, &mut tables)?,
            DQT => parse_quantization_tables(segment, &mut tables)?,
            DRI => parse_restart_interval(segment)?,
            0xE0..=0xEF | COM => {}
            SOS => {
                let frame = frame.ok_or(Error::MissingFrameHeader)?;
                return parse_scan(segment, frame, tables, &data[position..]);
            }
            _ => return Err(Error::UnexpectedMarker { marker }),
        }
    }
}

fn read_marker(data: &[u8], position: &mut usize) -> Result<u8, Error> {
    if data.get(*position) != Some(&0xFF) {
        return match data.get(*position) {
            None => Err(Error::UnexpectedEndOfHeader),
            Some(_) => Err(Error::ExpectedMarker { offset: *position }),
        };
    }
    while data.get(*position) == Some(&0xFF) {
        *position += 1;
    }
    let marker = *data.get(*position).ok_or(Error::UnexpectedEndOfHeader)?;
    *position += 1;
    Ok(marker)
}

fn read_segment<'a>(data: &'a [u8], position: &mut usize, marker: u8) -> Result<&'a [u8], Error> {
    let length = match data.get(*position..*position + 2) {
        Some(&[high, low]) => usize::from(u16::from_be_bytes([high, low])),
        _ => return Err(Error::UnexpectedEndOfHeader),
    };
    if length < 2 {
        return Err(Error::MalformedSegment { marker });
    }
    let segment = data
        .get(*position + 2..*position + length)
        .ok_or(Error::UnexpectedEndOfHeader)?;
    *position += length;
    Ok(segment)
}

fn parse_frame(segment: &[u8]) -> Result<Frame, Error> {
    let malformed = Error::MalformedSegment {
        marker: SOF_BASELINE,
    };
    let &[
        precision,
        height_high,
        height_low,
        width_high,
        width_low,
        component_count,
        ref component_specs @ ..,
    ] = segment
    else {
        return Err(malformed);
    };
    if precision != 8 {
        return Err(Error::UnsupportedPrecision { bits: precision });
    }
    if usize::from(component_count) != COMPONENT_COUNT {
        return Err(Error::UnsupportedComponentCount {
            count: component_count,
        });
    }
    if component_specs.len() != COMPONENT_COUNT * 3 {
        return Err(malformed);
    }
    let mut components = [const {
        FrameComponent {
            id: 0,
            quantization_table: 0,
        }
    }; COMPONENT_COUNT];
    for (index, (spec, component)) in component_specs
        .chunks_exact(3)
        .zip(&mut components)
        .enumerate()
    {
        let sampling = (spec[1] >> 4, spec[1] & 0x0F);
        let expected_sampling = if index == 0 {
            LUMA_SAMPLING
        } else {
            CHROMA_SAMPLING
        };
        if sampling != expected_sampling {
            return Err(Error::UnsupportedSampling {
                component: index as u8,
                horizontal: sampling.0,
                vertical: sampling.1,
            });
        }
        if spec[2] > 3 {
            return Err(malformed);
        }
        *component = FrameComponent {
            id: spec[0],
            quantization_table: usize::from(spec[2]),
        };
    }
    let width = u16::from_be_bytes([width_high, width_low]);
    let height = u16::from_be_bytes([height_high, height_low]);
    if width == 0 || height == 0 || width % 8 != 0 || height % 8 != 0 {
        return Err(Error::UnsupportedDimensions { width, height });
    }
    Ok(Frame {
        width,
        height,
        components,
    })
}

fn parse_quantization_tables(mut segment: &[u8], tables: &mut Tables) -> Result<(), Error> {
    let malformed = Error::MalformedSegment { marker: DQT };
    while let [precision_and_id, rest @ ..] = segment {
        let id = usize::from(precision_and_id & 0x0F);
        let value_size = match precision_and_id >> 4 {
            0 => 1,
            1 => 2,
            _ => return Err(malformed),
        };
        let values = rest.get(..64 * value_size).ok_or(malformed)?;
        let slot = tables.quantization.get_mut(id).ok_or(malformed)?;
        let mut table = [0u16; 64];
        for (entry, bytes) in table.iter_mut().zip(values.chunks_exact(value_size)) {
            *entry = bytes
                .iter()
                .fold(0, |value, &byte| (value << 8) | u16::from(byte));
        }
        *slot = Some(table);
        segment = &rest[64 * value_size..];
    }
    Ok(())
}

fn parse_huffman_tables(mut segment: &[u8], tables: &mut Tables) -> Result<(), Error> {
    let malformed = Error::MalformedSegment { marker: DHT };
    while let [class_and_id, rest @ ..] = segment {
        let id = usize::from(class_and_id & 0x0F);
        let slot = match class_and_id >> 4 {
            0 => tables.dc.get_mut(id),
            1 => tables.ac.get_mut(id),
            _ => None,
        }
        .ok_or(malformed)?;
        let code_counts: &[u8; 16] = rest
            .get(..16)
            .and_then(|counts| counts.try_into().ok())
            .ok_or(malformed)?;
        let symbol_count: usize = code_counts.iter().map(|&count| usize::from(count)).sum();
        let symbols = rest.get(16..16 + symbol_count).ok_or(malformed)?;
        *slot = Some(HuffmanTable::new(code_counts, symbols)?);
        segment = &rest[16 + symbol_count..];
    }
    Ok(())
}

fn parse_restart_interval(segment: &[u8]) -> Result<(), Error> {
    match segment {
        [0, 0] => Ok(()),
        [_, _] => Err(Error::UnsupportedRestartInterval),
        _ => Err(Error::MalformedSegment { marker: DRI }),
    }
}

fn parse_scan<'a>(
    segment: &[u8],
    frame: Frame,
    tables: Tables,
    scan_data: &'a [u8],
) -> Result<Header<'a>, Error> {
    let &[
        component_count,
        ref component_specs @ ..,
        spectral_start,
        spectral_end,
        approximation,
    ] = segment
    else {
        return Err(Error::MalformedSegment { marker: SOS });
    };
    if usize::from(component_count) != COMPONENT_COUNT
        || component_specs.len() != COMPONENT_COUNT * 2
        || (spectral_start, spectral_end, approximation) != (0, 63, 0)
    {
        return Err(Error::UnsupportedScan);
    }
    let mut components = [const {
        ComponentTables {
            quantization: [0; 64],
            dc_table: 0,
            ac_table: 0,
        }
    }; COMPONENT_COUNT];
    for ((spec, frame_component), component) in component_specs
        .chunks_exact(2)
        .zip(&frame.components)
        .zip(&mut components)
    {
        if spec[0] != frame_component.id {
            return Err(Error::UnsupportedScan);
        }
        let quantization_id = frame_component.quantization_table;
        let quantization =
            tables.quantization[quantization_id].ok_or(Error::MissingQuantizationTable {
                id: quantization_id as u8,
            })?;
        let dc_table = usize::from(spec[1] >> 4);
        let ac_table = usize::from(spec[1] & 0x0F);
        ensure_defined(&tables.dc, dc_table, HuffmanClass::Dc)?;
        ensure_defined(&tables.ac, ac_table, HuffmanClass::Ac)?;
        *component = ComponentTables {
            quantization,
            dc_table,
            ac_table,
        };
    }
    Ok(Header {
        width: frame.width,
        height: frame.height,
        components,
        dc_tables: tables.dc.map(Option::unwrap_or_default),
        ac_tables: tables.ac.map(Option::unwrap_or_default),
        scan_data,
    })
}

fn ensure_defined(
    tables: &[Option<HuffmanTable>; 2],
    id: usize,
    class: HuffmanClass,
) -> Result<(), Error> {
    match tables.get(id) {
        Some(Some(_)) => Ok(()),
        _ => Err(Error::MissingHuffmanTable {
            class,
            id: id as u8,
        }),
    }
}
