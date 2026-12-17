use numrs2::array::Array;

use super::color_transforms::{BT709, BT2020, DCIP3, Mappings, Pipeline, Primaries, Transform};

use super::image_array::{ColorError, ImageArray};
// ============================================================
// Per-value transforms: transfer functions and arbitrary closures
// ============================================================

/// Any f64 -> f64 function applied to every value, as a pipeline step.
/// e.g. `Map(|x| x.clamp(0.0, 1.0))` or `Map(|x| x * 203.0)`.
pub struct Map<F>(pub F);

impl<F: Fn(f64) -> f64> Transform for Map<F> {
    fn apply(&self, img: &ImageArray) -> Result<ImageArray, ColorError> {
        let shape = img.array().shape();
        let v: Vec<f64> = img.array().to_vec().into_iter().map(&self.0).collect();
        ImageArray::new(Array::from_vec(v).reshape(&shape))
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Transfer {
    Hlg,        // BT.2100 HLG, scene-referred, no OOTF
    Pq,         // SMPTE ST 2084; linear side normalized so 1.0 = 10000 nits
    Srgb,       // piecewise sRGB
    Gamma(f64), // pure power law, e.g. Gamma(2.4)
}

#[derive(Clone, Copy, Debug)]
enum Direction {
    EOTF,
    OETF,
}

/// A transfer function in one direction, usable as a pipeline step.
#[derive(Clone, Copy, Debug)]
pub struct TransferStep {
    tf: Transfer,
    dir: Direction,
}

impl Transfer {
    /// signal -> linear (HLG: inverse OETF, PQ: EOTF, sRGB/gamma: EOTF)
    pub fn eotf(self) -> TransferStep {
        TransferStep {
            tf: self,
            dir: Direction::EOTF,
        }
    }
    /// linear -> signal (HLG: OETF, PQ: inverse EOTF, sRGB/gamma: OETF)
    pub fn oetf(self) -> TransferStep {
        TransferStep {
            tf: self,
            dir: Direction::OETF,
        }
    }

    fn eval(self, dir: Direction, v: f64) -> f64 {
        match (self, dir) {
            (Transfer::Hlg, Direction::EOTF) => hlg_eotf(v),
            (Transfer::Hlg, Direction::OETF) => hlg_oetf(v),
            (Transfer::Pq, Direction::EOTF) => pq_eotf(v),
            (Transfer::Pq, Direction::OETF) => pq_oetf(v),
            (Transfer::Srgb, Direction::EOTF) => srgb_eotf(v),
            (Transfer::Srgb, Direction::OETF) => srgb_oetf(v),
            (Transfer::Gamma(g), Direction::EOTF) => spow(v, g),
            (Transfer::Gamma(g), Direction::OETF) => spow(v, 1.0 / g),
        }
    }
}

impl Transform for TransferStep {
    fn apply(&self, img: &ImageArray) -> Result<ImageArray, ColorError> {
        let shape = img.array().shape();
        let v: Vec<f64> = img
            .array()
            .to_vec()
            .into_iter()
            .map(|x| self.tf.eval(self.dir, x))
            .collect();
        ImageArray::new(Array::from_vec(v).reshape(&shape))
    }
}

// ---- the curves (private) ----

/// Sign-preserving power, so out-of-gamut negatives don't become NaN.
fn spow(v: f64, p: f64) -> f64 {
    v.signum() * v.abs().powf(p)
}

// HLG (BT.2100)
const HA: f64 = 0.178_832_77;
const HB: f64 = 0.284_668_92; // 1 - 4a
const HC: f64 = 0.559_910_73; // 0.5 - a*ln(4a)

fn hlg_eotf(e: f64) -> f64 {
    let e = e.max(0.0);
    if e <= 0.5 {
        e * e / 3.0
    } else {
        (((e - HC) / HA).exp() + HB) / 12.0
    }
}
fn hlg_oetf(l: f64) -> f64 {
    let l = l.max(0.0);
    if l <= 1.0 / 12.0 {
        (3.0 * l).sqrt()
    } else {
        HA * (12.0 * l - HB).ln() + HC
    }
}

// PQ (ST 2084)
const M1: f64 = 2610.0 / 16384.0;
const M2: f64 = 2523.0 / 4096.0 * 128.0;
const C1: f64 = 3424.0 / 4096.0;
const C2: f64 = 2413.0 / 4096.0 * 32.0;
const C3: f64 = 2392.0 / 4096.0 * 32.0;

fn pq_eotf(e: f64) -> f64 {
    let p = e.max(0.0).powf(1.0 / M2);
    ((p - C1).max(0.0) / (C2 - C3 * p)).powf(1.0 / M1)
}
fn pq_oetf(y: f64) -> f64 {
    let p = y.max(0.0).powf(M1);
    ((C1 + C2 * p) / (1.0 + C3 * p)).powf(M2)
}

// sRGB
fn srgb_eotf(v: f64) -> f64 {
    let a = v.abs();
    let l = if a <= 0.04045 {
        a / 12.92
    } else {
        ((a + 0.055) / 1.055).powf(2.4)
    };
    l.copysign(v)
}
fn srgb_oetf(l: f64) -> f64 {
    let a = l.abs();
    let v = if a <= 0.003_130_8 {
        12.92 * a
    } else {
        1.055 * a.powf(1.0 / 2.4) - 0.055
    };
    v.copysign(l)
}

#[cfg(test)]
mod tests {
    use super::*;
    use numrs2::prelude as np;

    fn create_array() -> np::Array<f32> {
        let (w, h) = (256usize, 256usize);
        let mut rgb = Vec::with_capacity(w * h * 3);

        for y in 0..h {
            for x in 0..w {
                rgb.extend([x as f32 / 255.0, y as f32 / 255.0, 0.5]);
            }
        }
        np::Array::from_vec(rgb).reshape(&[h, w, 3])
    }

    #[test]
    fn see_working() -> Result<(), ColorError> {
        /////‐-----
        let bt2020 = Mappings::new(&BT2020)?;
        let bt709 = Mappings::new(&BT709)?;

        let pipeline = Pipeline::new()
            .then(Transfer::Hlg.eotf()) // signal -> scene-linear
            .then(bt2020.rgb_to_xyz())
            .then(bt709.xyz_to_rgb())
            .then(Map(|x: f64| x.clamp(0.0, 1.0))) // explicit, optional clip step
            .then(Transfer::Srgb.oetf()); // linear -> display signal

        let rgb_array_f32 = create_array();
        let img = ImageArray::from_f32(&rgb_array_f32).expect("Cant get image"); // shape checked here, once

        let out = pipeline.apply(&img).expect("pipeline failure");
        Ok(())
    }
}
