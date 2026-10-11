const FRACTION_BITS: u32 = 16;
const ROUNDING: i32 = 1 << (FRACTION_BITS - 1);
const CR_TO_RED: i32 = 91_881;
const CB_TO_GREEN: i32 = 22_554;
const CR_TO_GREEN: i32 = 46_802;
const CB_TO_BLUE: i32 = 116_130;

/// Converts one 8x8 luma block plus the matching half of the horizontally subsampled
/// chroma blocks (JFIF YCbCr) into RGB pixels.
pub(crate) fn ycbcr_422_to_rgb(
    luma: &[u8; 64],
    blue_chroma: &[u8; 64],
    red_chroma: &[u8; 64],
    chroma_column_offset: usize,
    pixels: &mut [[u8; 3]; 64],
) {
    for row in 0..8 {
        for chroma_column in 0..4 {
            let chroma_index = row * 8 + chroma_column_offset + chroma_column;
            let blue_difference = i32::from(blue_chroma[chroma_index]) - 128;
            let red_difference = i32::from(red_chroma[chroma_index]) - 128;
            let red_offset = (CR_TO_RED * red_difference + ROUNDING) >> FRACTION_BITS;
            let green_offset =
                (ROUNDING - CB_TO_GREEN * blue_difference - CR_TO_GREEN * red_difference)
                    >> FRACTION_BITS;
            let blue_offset = (CB_TO_BLUE * blue_difference + ROUNDING) >> FRACTION_BITS;

            let first_pixel = row * 8 + chroma_column * 2;
            for pixel_index in first_pixel..first_pixel + 2 {
                let y = i32::from(luma[pixel_index]);
                pixels[pixel_index] = [
                    clamp_to_u8(y + red_offset),
                    clamp_to_u8(y + green_offset),
                    clamp_to_u8(y + blue_offset),
                ];
            }
        }
    }
}

fn clamp_to_u8(value: i32) -> u8 {
    value.clamp(0, 255) as u8
}
