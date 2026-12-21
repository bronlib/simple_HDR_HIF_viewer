

pub mod color_transforms;
pub mod decode_hif;
pub mod decode_heic;
pub mod filters;
pub mod image_array;
pub mod transfer_functions;


use numrs2::prelude::Array;


fn all_close(
    a: &Array<f64>,
    b: &Array<f64>,
    rtol: f64,
    atol: f64,
) -> bool {
    if a.shape() != b.shape() {
        return false;
    }

    let av = a.to_vec();
    let bv = b.to_vec();

    av.iter()
    .zip(&bv)
    .all(|(x, y)| (x - y).abs() <= atol + rtol * y.abs())
}


#[cfg(test)]
mod tests{




}



