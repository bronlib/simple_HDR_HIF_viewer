

use std::fmt;
use numrs2::array::Array;


// ============================================================
// 4. Errors: library code returns these instead of panicking
// ============================================================

#[derive(Debug)]
pub enum ColorError {
    BadShape(Vec<usize>),
    SingularMatrix,
    Numrs2(String),
}

impl fmt::Display for ColorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ColorError::BadShape(s) => write!(f, "expected shape (h, w, 3), got {s:?}"),
            ColorError::SingularMatrix => write!(f, "singular matrix"),
            ColorError::Numrs2(e) => write!(f, "numrs2 error: {e}"),
        }
    }
}
impl std::error::Error for ColorError {}


// ============================================================
// 1. Image_Array: the shape invariant is checked once, here
// ============================================================

/// An image of shape (h, w, 3), f64. Can only be built through `new`/`from_f32`.
#[derive(Clone)]
pub struct ImageArray(pub(crate) Array<f64>);

impl ImageArray {
    pub fn new(a: Array<f64>) -> Result<Self, ColorError> {
        let s = a.shape();
        if s.len() == 3 && s[2] == 3 { Ok(Self(a)) } else { Err(ColorError::BadShape(s)) }
    }

    /// Like `.astype(np.float64)`.
    pub fn from_f32(a: &Array<f32>) -> Result<Self, ColorError> {
        let shape = a.shape();
        let v: Vec<f64> = a.to_vec().into_iter().map(f64::from).collect();
        Self::new(Array::from_vec(v).reshape(&shape))
    }
    
    pub fn shape(&self) -> Vec<usize> {
        self.0.shape()
    }

    pub fn to_f32(&self) -> Array<f32> {
        let shape = self.0.shape();
        let v: Vec<f32> = self.0.to_vec().into_iter().map(|x| x as f32).collect();
        Array::from_vec(v).reshape(&shape)
    }


    pub fn array(&self) -> &Array<f64> { &self.0 }
    pub fn into_array(self) -> Array<f64> { self.0 }
}



/// Interleave three row-major planes (each h rows of width w) into an
/// Array<f32> of shape (h, w, 3).
pub fn triplet2numrs2(w: usize, h: usize, r: &[f32], g: &[f32], b: &[f32]) -> ImageArray{
    let n = w * h;
    assert!(r.len() == n && g.len() == n && b.len() == n, "plane length != w*h");

    let mut data = Vec::with_capacity(n * 3);
    for i in 0..n {
        data.push(r[i]);
        data.push(g[i]);
        data.push(b[i]);
    }

    let ycbcr_array_f32 = Array::from_vec(data).reshape(&[h, w, 3]);
    ImageArray::from_f32(&ycbcr_array_f32).expect("unable to crate ycbcr")
}


pub fn numrs2triplet(image: &ImageArray) -> (usize, usize, Vec<f32>, Vec<f32>, Vec<f32>) {
    let shape = image.shape();
    assert_eq!(shape.len(), 3, "image must have shape (h, w, 3)");
    assert_eq!(shape[2], 3, "image must have 3 channels");

    let h = shape[0];
    let w = shape[1];
    let data = image.to_f32().to_vec();

    let mut r = Vec::with_capacity(w * h);
    let mut g = Vec::with_capacity(w * h);
    let mut b = Vec::with_capacity(w * h);



    for pixel in data.chunks_exact(3) {
        r.push(pixel[0]);
        g.push(pixel[1]);
        b.push(pixel[2]);
    }

    (w, h, r, g, b)
}



