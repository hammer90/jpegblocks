use crate::error::Error;
use crate::header::{ComponentTables, Header};
use crate::huffman::{BitReader, HuffmanTable};
use crate::idct::idct_8x8;

const ZIGZAG_TO_NATURAL: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

const MAX_DC_DIFFERENCE_BITS: u8 = 11;
const MAX_AC_COEFFICIENT_BITS: u8 = 10;
const LUMA: usize = 0;
const CB: usize = 1;
const CR: usize = 2;

/// Samples of one 16x8 pixel MCU of a 4:2:2 image: two luma blocks sharing one Cb and one Cr block.
pub(crate) struct Mcu {
    pub(crate) luma: [[u8; 64]; 2],
    pub(crate) cb: [u8; 64],
    pub(crate) cr: [u8; 64],
}

impl Default for Mcu {
    fn default() -> Self {
        Mcu {
            luma: [[0; 64]; 2],
            cb: [0; 64],
            cr: [0; 64],
        }
    }
}

pub(crate) struct ScanDecoder<'a> {
    bits: BitReader<'a>,
    components: [ComponentTables; 3],
    dc_tables: [HuffmanTable; 2],
    ac_tables: [HuffmanTable; 2],
    dc_predictions: [i32; 3],
}

impl<'a> ScanDecoder<'a> {
    pub(crate) fn new(header: Header<'a>) -> Self {
        ScanDecoder {
            bits: BitReader::new(header.scan_data),
            components: header.components,
            dc_tables: header.dc_tables,
            ac_tables: header.ac_tables,
            dc_predictions: [0; 3],
        }
    }

    pub(crate) fn decode_mcu(&mut self, mcu: &mut Mcu) -> Result<(), Error> {
        self.decode_block(LUMA, &mut mcu.luma[0])?;
        self.decode_block(LUMA, &mut mcu.luma[1])?;
        self.decode_block(CB, &mut mcu.cb)?;
        self.decode_block(CR, &mut mcu.cr)?;
        if self.bits.is_overrun() {
            return Err(Error::UnexpectedEndOfScan);
        }
        Ok(())
    }

    fn decode_block(&mut self, component: usize, samples: &mut [u8; 64]) -> Result<(), Error> {
        let tables = &self.components[component];
        let quantization = &tables.quantization;
        let mut coefficients = [0i32; 64];

        let dc_bits = self.dc_tables[tables.dc_table].decode(&mut self.bits)?;
        if dc_bits > MAX_DC_DIFFERENCE_BITS {
            return Err(Error::InvalidCoefficient);
        }
        let dc_difference = extend(self.bits.read(u32::from(dc_bits)), dc_bits);
        let prediction = &mut self.dc_predictions[component];
        *prediction = prediction.wrapping_add(dc_difference);
        coefficients[0] = prediction.wrapping_mul(i32::from(quantization[0]));

        let ac_table = &self.ac_tables[tables.ac_table];
        let mut index = 1;
        while index < 64 {
            let run_and_bits = ac_table.decode(&mut self.bits)?;
            let run = usize::from(run_and_bits >> 4);
            let bits = run_and_bits & 0x0F;
            if bits == 0 {
                if run != 15 {
                    break;
                }
                index += 16;
                continue;
            }
            index += run;
            if index > 63 || bits > MAX_AC_COEFFICIENT_BITS {
                return Err(Error::InvalidCoefficient);
            }
            let value = extend(self.bits.read(u32::from(bits)), bits);
            coefficients[ZIGZAG_TO_NATURAL[index]] = value * i32::from(quantization[index]);
            index += 1;
        }

        idct_8x8(&coefficients, samples);
        Ok(())
    }
}

fn extend(value: u32, bits: u8) -> i32 {
    let value = value as i32;
    if bits == 0 || value >= 1 << (bits - 1) {
        value
    } else {
        value - (1 << bits) + 1
    }
}
