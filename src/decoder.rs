use crate::bitreader::BitReader;
use crate::header::{ComponentTables, Tables};
use crate::idct::inverse_dct;
use crate::lookup::HuffmanLookup;
use crate::{DctMcu, Error};

const END_OF_IMAGE: u8 = 0xD9;
const ZERO_RUN_LENGTH: u8 = 0xF0;
const ZERO_RUN: usize = 16;

/// Maps the zigzag index of a coefficient to its natural (row major) index.
pub(crate) const ZIGZAG_TO_NATURAL: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// Order of the blocks inside a 4:2:2 MCU: two luma blocks followed by Cb and Cr.
const MCU_BLOCK_COMPONENTS: [usize; 4] = [0, 0, 1, 2];

/// Samples of one decoded 16x8 pixel MCU.
pub(crate) struct Mcu {
    pub(crate) luma: [[u8; 64]; 2],
    pub(crate) blue_chroma: [u8; 64],
    pub(crate) red_chroma: [u8; 64],
}

impl Mcu {
    pub(crate) const fn new() -> Self {
        Self {
            luma: [[0; 64]; 2],
            blue_chroma: [0; 64],
            red_chroma: [0; 64],
        }
    }

    fn block_mut(&mut self, index: usize) -> &mut [u8; 64] {
        match index {
            0 | 1 => &mut self.luma[index],
            2 => &mut self.blue_chroma,
            _ => &mut self.red_chroma,
        }
    }
}

pub(crate) struct McuDecoder<'a, L: HuffmanLookup> {
    tables: Tables<L>,
    reader: BitReader<'a>,
    dc_predictions: [i16; 3],
}

impl<'a, L: HuffmanLookup> McuDecoder<'a, L> {
    pub(crate) fn new(tables: Tables<L>, reader: BitReader<'a>) -> Self {
        Self {
            tables,
            reader,
            dc_predictions: [0; 3],
        }
    }

    pub(crate) fn decode(&mut self, mcu: &mut Mcu) -> Result<(), Error> {
        for (block_index, component) in MCU_BLOCK_COMPONENTS.into_iter().enumerate() {
            let mut coefficients = [0; 64];
            self.decode_coefficients(component, |index, value| {
                coefficients[ZIGZAG_TO_NATURAL[index]] = value;
            })?;
            inverse_dct(&coefficients, mcu.block_mut(block_index));
        }
        Ok(())
    }

    /// Like [`McuDecoder::decode`], but stops before the IDCT. All blocks of `mcu` must be
    /// [`DctBlock::ZERO`], only the coefficients that are not 0 are written.
    pub(crate) fn decode_dct(&mut self, mcu: &mut DctMcu) -> Result<(), Error> {
        for (block_index, component) in MCU_BLOCK_COMPONENTS.into_iter().enumerate() {
            let block = mcu.block_mut(block_index);
            self.decode_coefficients(component, |index, value| block.set(index, value))?;
        }
        Ok(())
    }

    pub(crate) fn expect_end_of_image(&self) -> Result<(), Error> {
        match self.reader.marker_after_entropy_data() {
            Some(END_OF_IMAGE) => Ok(()),
            _ => Err(Error::MissingEndOfImage),
        }
    }

    /// Decodes one block and passes every coefficient stored in the file to `store`, dequantized
    /// and with its zigzag index (below 64, ascending). The DC coefficient always comes first,
    /// the other ones are left out where the file has a run of zeros.
    fn decode_coefficients(
        &mut self,
        component: usize,
        mut store: impl FnMut(usize, i32),
    ) -> Result<(), Error> {
        let ComponentTables {
            quantization,
            dc,
            ac,
        } = self.tables.components[component];
        let quantization = &self.tables.quantization[quantization];
        let reader = &mut self.reader;

        let dc_category = self.tables.dc[dc].decode(reader)?;
        let dc_difference = reader.receive_extended(dc_category)? as i16;
        let dc_prediction = &mut self.dc_predictions[component];
        *dc_prediction = dc_prediction.saturating_add(dc_difference);
        store(0, i32::from(*dc_prediction) * i32::from(quantization[0]));

        let ac_table = &self.tables.ac[ac];
        let mut index = 1;
        while index < 64 {
            let symbol = ac_table.decode(reader)?;
            let (zero_run, category) = (usize::from(symbol >> 4), symbol & 0x0F);
            if category == 0 {
                if symbol != ZERO_RUN_LENGTH {
                    break;
                }
                index += ZERO_RUN;
                continue;
            }
            index += zero_run;
            if index >= 64 {
                return Err(Error::CorruptEntropyData);
            }
            let value = reader.receive_extended(category)?;
            store(index, value * i32::from(quantization[index]));
            index += 1;
        }
        Ok(())
    }
}
