use numrs2::array::Array;

use super::image_array::{ColorError, ImageArray};

// ============================================================
// 3. One trait for every transform, plus a chainable pipeline
// ============================================================

pub trait Transform {
    fn apply(&self, img: &ImageArray) -> Result<ImageArray, ColorError>;
}

#[derive(Default)]
pub struct Pipeline(Vec<Box<dyn Transform>>);

impl Pipeline {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn then(mut self, t: impl Transform + 'static) -> Self {
        self.0.push(Box::new(t));
        self
    }
}

impl Transform for Pipeline {
    fn apply(&self, img: &ImageArray) -> Result<ImageArray, ColorError> {
        let mut cur = img.clone();
        for t in &self.0 {
            cur = t.apply(&cur)?;
        }
        Ok(cur)
    }
}

// ============================================================
// 2. Private internals: M3, apply_matrix, the matrix maths
// ============================================================

#[derive(Clone, Copy, Debug)]
struct M3([[f64; 3]; 3]);

impl M3 {
    fn mul(&self, o: &M3) -> M3 {
        let mut r = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                for k in 0..3 {
                    r[i][j] += self.0[i][k] * o.0[k][j];
                }
            }
        }
        M3(r)
    }
    fn mul_vec(&self, v: [f64; 3]) -> [f64; 3] {
        let mut r = [0.0; 3];
        for i in 0..3 {
            for k in 0..3 {
                r[i] += self.0[i][k] * v[k];
            }
        }
        r
    }
    fn transpose(&self) -> M3 {
        let mut r = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                r[j][i] = self.0[i][j];
            }
        }
        M3(r)
    }
    fn inv(&self) -> Result<M3, ColorError> {
        let a = &self.0;
        let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
            - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
            + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
        if det.abs() < 1e-12 {
            return Err(ColorError::SingularMatrix);
        }
        let d = 1.0 / det;
        Ok(M3([
            [
                (a[1][1] * a[2][2] - a[1][2] * a[2][1]) * d,
                -(a[0][1] * a[2][2] - a[0][2] * a[2][1]) * d,
                (a[0][1] * a[1][2] - a[0][2] * a[1][1]) * d,
            ],
            [
                -(a[1][0] * a[2][2] - a[1][2] * a[2][0]) * d,
                (a[0][0] * a[2][2] - a[0][2] * a[2][0]) * d,
                -(a[0][0] * a[1][2] - a[0][2] * a[1][0]) * d,
            ],
            [
                (a[1][0] * a[2][1] - a[1][1] * a[2][0]) * d,
                -(a[0][0] * a[2][1] - a[0][1] * a[2][0]) * d,
                (a[0][0] * a[1][1] - a[0][1] * a[1][0]) * d,
            ],
        ]))
    }
    fn to_array(&self) -> Array<f64> {
        Array::from_vec(self.0.iter().flatten().copied().collect()).reshape(&[3, 3])
    }
}

/// NumPy's `img @ m.T`, on the flattened (h*w, 3) view.
fn apply_matrix(img: &ImageArray, m: &M3) -> Result<ImageArray, ColorError> {
    let shape = img.0.shape();
    let n = img.0.size() / 3;
    let out = img
        .0
        .clone()
        .reshape(&[n, 3])
        .matmul(&m.transpose().to_array())
        .map_err(|e| ColorError::Numrs2(e.to_string()))?
        .reshape(&shape);
    Ok(ImageArray(out))
}

/// 4 chromaticity pairs (R,G,B,W) -> 3x3 RGB->XYZ matrix.
fn rgb2xyz_conv_mat(p: [[f64; 4]; 2]) -> Result<M3, ColorError> {
    let z: Vec<f64> = (0..4).map(|j| 1.0 - p[0][j] - p[1][j]).collect();
    let mrgb = M3([
        [p[0][0], p[0][1], p[0][2]],
        [p[1][0], p[1][1], p[1][2]],
        [z[0], z[1], z[2]],
    ]);
    let mw = [p[0][3] / p[1][3], 1.0, z[3] / p[1][3]];

    let mrgb_inv = mrgb.inv()?;
    let v = mrgb_inv.mul_vec(mw);

    let mut out = mrgb_inv;
    for i in 0..3 {
        for j in 0..3 {
            out.0[i][j] /= v[i];
        }
    }
    out.inv()
}

// ============================================================
// Public vocabulary: primaries, typed transforms, builders
// ============================================================

#[derive(Clone, Copy, Debug)]
pub struct Chromaticities {
    pub xy: [[f64; 4]; 2],
}

pub trait Primaries {
    fn coords(&self) -> [[f64; 4]; 2];
}

// Runtime chromaticities, e.g. display characteristics
impl Primaries for Chromaticities {
    fn coords(&self) -> [[f64; 4]; 2] {
        self.xy
    }
}

// BT.2020
pub struct BT2020;

impl Primaries for BT2020 {
    fn coords(&self) -> [[f64; 4]; 2] {
        [[0.708, 0.170, 0.131, 0.3127], [0.292, 0.797, 0.046, 0.3290]]
    }
}

// BT.709
pub struct BT709;

impl Primaries for BT709 {
    fn coords(&self) -> [[f64; 4]; 2] {
        [[0.640, 0.300, 0.150, 0.3127], [0.330, 0.600, 0.060, 0.3290]]
    }
}

// BT.709
pub struct DCIP3;

impl Primaries for DCIP3 {
    fn coords(&self) -> [[f64; 4]; 2] {
        [[0.680, 0.265, 0.150, 0.3140], [0.320, 0.690, 0.060, 0.3510]]
    }
}

macro_rules! linear_transform {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug)]
        pub struct $name(M3);

        impl Transform for $name {
            fn apply(&self, img: &ImageArray) -> Result<ImageArray, ColorError> {
                apply_matrix(img, &self.0)
            }
        }
    )*};
    }

linear_transform! {
    /// Linear RGB -> CIE XYZ.
    RgbToXyz,
    /// CIE XYZ -> linear RGB.
    XyzToRgb,
    /// R'G'B' -> Y'CbCr (Cb, Cr in about -0.5..0.5).
    RgbToYCbCr,
    /// Y'CbCr -> R'G'B'.
    YCbCrToRgb,
    /// RGB in primaries A -> RGB in primaries B.
    F2T,
}

////--helpers

pub struct Mappings {
    rgb2xyz: M3,
    xyz2rgb: M3,
    rgb2ycbcr: M3,
    ycbcr2rgb: M3,
}

impl Mappings {
    pub fn new<F: Primaries>(p: &F) -> Result<Self, ColorError> {
        let rgb2xyz = rgb2xyz_conv_mat(p.coords())?;
        let xyz2rgb = rgb2xyz.inv()?;

        let y = rgb2xyz.0[1]; // luma row
        let cb = [-y[0], -y[1], 1.0 - y[2]];
        let cr = [1.0 - y[0], -y[1], -y[2]];
        let rgb2ycbcr = M3([
            y,
            cb.map(|v| v / (2.0 * cb[2])),
            cr.map(|v| v / (2.0 * cr[0])),
        ]);
        let ycbcr2rgb = rgb2ycbcr.inv()?;

        Ok(Self {
            rgb2xyz,
            xyz2rgb,
            rgb2ycbcr,
            ycbcr2rgb,
        })
    }

    pub fn rgb_to_xyz(&self) -> RgbToXyz {
        RgbToXyz(self.rgb2xyz)
    }
    pub fn xyz_to_rgb(&self) -> XyzToRgb {
        XyzToRgb(self.xyz2rgb)
    }
    pub fn rgb_to_ycbcr(&self) -> RgbToYCbCr {
        RgbToYCbCr(self.rgb2ycbcr)
    }
    pub fn ycbcr_to_rgb(&self) -> YCbCrToRgb {
        YCbCrToRgb(self.ycbcr2rgb)
    }
}

pub struct Conversions {
    rgb2rgb: M3,
}

impl Conversions {
    pub fn new<F: Primaries, T: Primaries>(a: &F, b: &T) -> Result<Self, ColorError> {
        let ma = Mappings::new(a)?;
        let mb = Mappings::new(b)?;
        Ok(Self {
            rgb2rgb: mb.xyz2rgb.mul(&ma.rgb2xyz),
        })
    }

    pub fn rgb_to_rgb(&self) -> F2T {
        F2T(self.rgb2rgb)
    }
}

/// CIE XYZ -> CIE 1976 u'v' with luminance Y.
#[derive(Clone, Copy, Debug, Default)]
pub struct XyzToYupvp;

impl Transform for XyzToYupvp {
    fn apply(&self, img: &ImageArray) -> Result<ImageArray, ColorError> {
        xyz2yupvp(img)
    }
}

/// CIE 1976 Y u'v' -> CIE XYZ.
#[derive(Clone, Copy, Debug, Default)]
pub struct YupvpToXyz;

impl Transform for YupvpToXyz {
    fn apply(&self, img: &ImageArray) -> Result<ImageArray, ColorError> {
        yupvp2xyz(img)
    }
}

/// Create an XYZ -> Y u'v' transform for use in a [`Pipeline`].
pub fn xyz_to_yupvp() -> XyzToYupvp {
    XyzToYupvp
}

/// Create a Y u'v' -> XYZ transform for use in a [`Pipeline`].
pub fn yupvp_to_xyz() -> YupvpToXyz {
    YupvpToXyz
}

pub fn xyz2yupvp(xyz: &ImageArray) -> Result<ImageArray, ColorError> {
    let whitepoint_u = 0.1978f64;
    let whitepoint_v = 0.4683f64;
    let shape = xyz.shape();
    let input = xyz.array().to_vec();
    let mut output = Vec::with_capacity(input.len());

    for pixel in input.chunks_exact(3) {
        let [x, y, z] = [pixel[0], pixel[1], pixel[2]];
        let norm = x + y * 15.0 + z * 3.0;

        let (u, v) = if norm > 0.0 {
            (
                (x * 4.0 / norm).clamp(0.0, 1.0),
                (y * 9.0 / norm).clamp(0.0, 1.0),
            )
        } else {
            (whitepoint_u.clamp(0.0, 1.0), whitepoint_v.clamp(0.0, 1.0))
        };

        output.extend_from_slice(&[y, u, v]);
    }

    ImageArray::new(Array::from_vec(output).reshape(&shape))
}

pub fn yupvp2xyz(yuv: &ImageArray) -> Result<ImageArray, ColorError> {
    let whitepoint_u = 0.1978f64;
    let whitepoint_v = 0.4683f64;
    let shape = yuv.shape();
    let input = yuv.array().to_vec();
    let mut output = Vec::with_capacity(input.len());

    for pixel in input.chunks_exact(3) {
        let y = pixel[0].max(0.0);
        let u = pixel[1].clamp(0.0, 1.0);
        let v = pixel[2].clamp(0.0, 1.0);

        // Match the Python fallback used when v == 0.
        let (x, z) = if v > 0.0 {
            let nom = 4.0 * v;
            (y * u * 9.0 / nom, y * (12.0 - 3.0 * u - 20.0 * v) / nom)
        } else {
            let nom = 4.0 * whitepoint_v;
            (
                y * whitepoint_u * 9.0 / nom,
                y * (12.0 - 3.0 * whitepoint_u - 20.0 * whitepoint_v) / nom,
            )
        };

        output.extend_from_slice(&[x.max(0.0), y, z.max(0.0)]);
    }

    ImageArray::new(Array::from_vec(output).reshape(&shape))
}

////------

#[cfg(test)]
pub mod tests {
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

    pub fn see_working_cs(img: &ImageArray) -> Result<ImageArray, ColorError> {
        // let img = ImageArray::from_f32(&rgb_array_f32)?; // shape checked here, once

        let conv = Conversions::new(&BT2020, &BT709)?;
        let ycc = Mappings::new(&BT709)?;

        let pipeline = Pipeline::new()
            .then(conv.rgb_to_rgb()) // BT.2020 -> BT.709 primaries
            .then(ycc.rgb_to_ycbcr()); // then to Y'CbCr

        pipeline.apply(&img)
    }
}
