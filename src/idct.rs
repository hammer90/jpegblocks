//! Integer IDCT as used by stb_image (jidctint-style AAN variant with 12 bit constants).

use core::num::Wrapping;

// Wrapping arithmetic keeps corrupt coefficients from panicking; valid data never overflows.
type W = Wrapping<i32>;

const fn fixed(value: f64) -> W {
    Wrapping((value * 4096.0 + 0.5) as i32)
}

struct Butterfly {
    even: [W; 4],
    odd: [W; 4],
}

fn idct_1d(s: [W; 8]) -> Butterfly {
    let p1 = (s[2] + s[6]) * fixed(0.5411961);
    let t2 = p1 + s[6] * fixed(-1.847759065);
    let t3 = p1 + s[2] * fixed(0.765366865);
    let t0 = (s[0] + s[4]) << 12;
    let t1 = (s[0] - s[4]) << 12;
    let even = [t0 + t3, t1 + t2, t1 - t2, t0 - t3];

    let (t0, t1, t2, t3) = (s[7], s[5], s[3], s[1]);
    let p3 = t0 + t2;
    let p4 = t1 + t3;
    let p1 = t0 + t3;
    let p2 = t1 + t2;
    let p5 = (p3 + p4) * fixed(1.175875602);
    let t0 = t0 * fixed(0.298631336);
    let t1 = t1 * fixed(2.053119869);
    let t2 = t2 * fixed(3.072711026);
    let t3 = t3 * fixed(1.501321110);
    let p1 = p5 + p1 * fixed(-0.899976223);
    let p2 = p5 + p2 * fixed(-2.562915447);
    let p3 = p3 * fixed(-1.961570560);
    let p4 = p4 * fixed(-0.390180644);
    let odd = [t3 + p1 + p4, t2 + p2 + p3, t1 + p2 + p4, t0 + p1 + p3];

    Butterfly { even, odd }
}

/// Transforms dequantized coefficients (natural order) into level shifted 8 bit samples.
pub(crate) fn idct_8x8(coefficients: &[i32; 64], samples: &mut [u8; 64]) {
    let mut intermediate = [Wrapping(0i32); 64];

    for column in 0..8 {
        let input: [W; 8] = core::array::from_fn(|row| Wrapping(coefficients[row * 8 + column]));
        if input[1..].iter().all(|value| value.0 == 0) {
            let dc = input[0] << 2;
            for row in 0..8 {
                intermediate[row * 8 + column] = dc;
            }
            continue;
        }
        let Butterfly { even, odd } = idct_1d(input);
        for i in 0..4 {
            let rounded = even[i] + Wrapping(512);
            intermediate[i * 8 + column] = (rounded + odd[i]) >> 10;
            intermediate[(7 - i) * 8 + column] = (rounded - odd[i]) >> 10;
        }
    }

    for row in 0..8 {
        let input: [W; 8] = core::array::from_fn(|column| intermediate[row * 8 + column]);
        let Butterfly { even, odd } = idct_1d(input);
        for i in 0..4 {
            let rounded_and_shifted = even[i] + Wrapping(65536 + (128 << 17));
            samples[row * 8 + i] = clamp_to_u8((rounded_and_shifted + odd[i]) >> 17);
            samples[row * 8 + 7 - i] = clamp_to_u8((rounded_and_shifted - odd[i]) >> 17);
        }
    }
}

fn clamp_to_u8(value: W) -> u8 {
    value.0.clamp(0, 255) as u8
}
