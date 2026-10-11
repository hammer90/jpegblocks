//! Integer inverse DCT following the "islow" algorithm of the IJG libjpeg (jidctint.c).

use core::num::Wrapping;

/// Corrupt input may overflow, which must result in garbage pixels instead of a panic.
type Fixed = Wrapping<i32>;

const CONST_BITS: usize = 13;
const PASS1_BITS: usize = 2;
const LEVEL_SHIFT: i32 = 128;

const FIX_0_298631336: Fixed = Wrapping(2446);
const FIX_0_390180644: Fixed = Wrapping(3196);
const FIX_0_541196100: Fixed = Wrapping(4433);
const FIX_0_765366865: Fixed = Wrapping(6270);
const FIX_0_899976223: Fixed = Wrapping(7373);
const FIX_1_175875602: Fixed = Wrapping(9633);
const FIX_1_501321110: Fixed = Wrapping(12299);
const FIX_1_847759065: Fixed = Wrapping(15137);
const FIX_1_961570560: Fixed = Wrapping(16069);
const FIX_2_053119869: Fixed = Wrapping(16819);
const FIX_2_562915447: Fixed = Wrapping(20995);
const FIX_3_072711026: Fixed = Wrapping(25172);

/// Transforms dequantized coefficients in natural (row major) order into level shifted samples.
pub(crate) fn inverse_dct(coefficients: &[i32; 64], samples: &mut [u8; 64]) {
    let mut workspace = [Wrapping(0); 64];

    for column in 0..8 {
        let input: [Fixed; 8] =
            core::array::from_fn(|row| Wrapping(coefficients[row * 8 + column]));
        let output = if input[1..].iter().all(|value| value.0 == 0) {
            [input[0] << PASS1_BITS; 8]
        } else {
            idct_1d(input).map(|value| descale(value, CONST_BITS - PASS1_BITS))
        };
        for (row, value) in output.into_iter().enumerate() {
            workspace[row * 8 + column] = value;
        }
    }

    for (input, samples) in workspace.chunks_exact(8).zip(samples.chunks_exact_mut(8)) {
        let input: [Fixed; 8] = core::array::from_fn(|column| input[column]);
        let output = if input[1..].iter().all(|value| value.0 == 0) {
            [descale(input[0], PASS1_BITS + 3); 8]
        } else {
            idct_1d(input).map(|value| descale(value, CONST_BITS + PASS1_BITS + 3))
        };
        for (sample, value) in samples.iter_mut().zip(output) {
            *sample = (value.0.wrapping_add(LEVEL_SHIFT)).clamp(0, 255) as u8;
        }
    }
}

fn descale(value: Fixed, bits: usize) -> Fixed {
    (value + Wrapping(1 << (bits - 1))) >> bits
}

fn idct_1d(x: [Fixed; 8]) -> [Fixed; 8] {
    let z1 = (x[2] + x[6]) * FIX_0_541196100;
    let even2 = z1 - x[6] * FIX_1_847759065;
    let even3 = z1 + x[2] * FIX_0_765366865;
    let even0 = (x[0] + x[4]) << CONST_BITS;
    let even1 = (x[0] - x[4]) << CONST_BITS;
    let tmp10 = even0 + even3;
    let tmp13 = even0 - even3;
    let tmp11 = even1 + even2;
    let tmp12 = even1 - even2;

    let z1 = x[7] + x[1];
    let z2 = x[5] + x[3];
    let z3 = x[7] + x[3];
    let z4 = x[5] + x[1];
    let z5 = (z3 + z4) * FIX_1_175875602;
    let z1 = -(z1 * FIX_0_899976223);
    let z2 = -(z2 * FIX_2_562915447);
    let z3 = z5 - z3 * FIX_1_961570560;
    let z4 = z5 - z4 * FIX_0_390180644;
    let odd0 = x[7] * FIX_0_298631336 + z1 + z3;
    let odd1 = x[5] * FIX_2_053119869 + z2 + z4;
    let odd2 = x[3] * FIX_3_072711026 + z2 + z3;
    let odd3 = x[1] * FIX_1_501321110 + z1 + z4;

    [
        tmp10 + odd3,
        tmp11 + odd2,
        tmp12 + odd1,
        tmp13 + odd0,
        tmp13 - odd0,
        tmp12 - odd1,
        tmp11 - odd2,
        tmp10 - odd3,
    ]
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    fn reference_inverse_dct(coefficients: &[i32; 64]) -> [u8; 64] {
        let scale = |frequency: usize| {
            if frequency == 0 {
                core::f64::consts::FRAC_1_SQRT_2
            } else {
                1.0
            }
        };
        core::array::from_fn(|index| {
            let (y, x) = ((index / 8) as f64, (index % 8) as f64);
            let mut sum = 0.0;
            for v in 0..8 {
                for u in 0..8 {
                    sum += scale(u)
                        * scale(v)
                        * f64::from(coefficients[v * 8 + u])
                        * ((2.0 * x + 1.0) * u as f64 * core::f64::consts::PI / 16.0).cos()
                        * ((2.0 * y + 1.0) * v as f64 * core::f64::consts::PI / 16.0).cos();
                }
            }
            (sum / 4.0 + 128.0).round().clamp(0.0, 255.0) as u8
        })
    }

    fn pseudo_random_coefficients(seed: u32) -> [i32; 64] {
        let mut state = seed;
        core::array::from_fn(|index| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let amplitude = if index == 0 {
                1024
            } else {
                256 / (1 + index as i32 / 4)
            };
            (state >> 8) as i32 % (amplitude + 1) - amplitude / 2
        })
    }

    #[test]
    fn matches_floating_point_reference() {
        for seed in 0..200 {
            let coefficients = pseudo_random_coefficients(seed);
            let mut samples = [0; 64];
            inverse_dct(&coefficients, &mut samples);
            let expected = reference_inverse_dct(&coefficients);
            for (actual, expected) in samples.iter().zip(expected) {
                assert!(
                    actual.abs_diff(expected) <= 1,
                    "seed {seed}: {samples:?} != {expected:?}"
                );
            }
        }
    }

    #[test]
    fn dc_only_block_is_flat() {
        let mut coefficients = [0; 64];
        coefficients[0] = -80;
        let mut samples = [0; 64];
        inverse_dct(&coefficients, &mut samples);
        assert_eq!(samples, [118; 64]);
    }

    #[test]
    fn extreme_coefficients_do_not_panic() {
        let mut samples = [0; 64];
        inverse_dct(&[i32::MAX; 64], &mut samples);
        inverse_dct(&[i32::MIN; 64], &mut samples);
    }
}
