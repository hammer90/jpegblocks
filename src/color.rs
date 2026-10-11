use crate::scan::Mcu;

const FRACTION_BITS: u32 = 16;
const ROUNDING: i32 = 1 << (FRACTION_BITS - 1);
const CR_TO_R: i32 = 91_881;
const CB_TO_G: i32 = 22_554;
const CR_TO_G: i32 = 46_802;
const CB_TO_B: i32 = 116_130;

/// Converts the left (`luma_half == 0`) or right 8x8 half of an MCU to RGB,
/// every chroma sample is shared by two horizontally adjacent pixels.
pub(crate) fn mcu_half_to_rgb(mcu: &Mcu, luma_half: usize) -> [[u8; 3]; 64] {
    let luma = &mcu.luma[luma_half];
    core::array::from_fn(|index| {
        let (row, column) = (index / 8, index % 8);
        let chroma_index = row * 8 + luma_half * 4 + column / 2;
        ycbcr_to_rgb(luma[index], mcu.cb[chroma_index], mcu.cr[chroma_index])
    })
}

fn ycbcr_to_rgb(y: u8, cb: u8, cr: u8) -> [u8; 3] {
    let y = i32::from(y);
    let cb = i32::from(cb) - 128;
    let cr = i32::from(cr) - 128;
    let r = y + ((CR_TO_R * cr + ROUNDING) >> FRACTION_BITS);
    let g = y + ((ROUNDING - CB_TO_G * cb - CR_TO_G * cr) >> FRACTION_BITS);
    let b = y + ((CB_TO_B * cb + ROUNDING) >> FRACTION_BITS);
    [clamp_to_u8(r), clamp_to_u8(g), clamp_to_u8(b)]
}

fn clamp_to_u8(value: i32) -> u8 {
    value.clamp(0, 255) as u8
}
