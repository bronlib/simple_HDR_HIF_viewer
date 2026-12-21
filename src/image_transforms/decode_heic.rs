
use std::fs;
use std::path::PathBuf;

use heic_decoder::{ColorInfo, decode};
use super::image_array::{ColorError, ImageArray, triplet2numrs2};


use crate::image_transforms::color_transforms::{
    BT709, BT2020, Conversions, DCIP3, Mappings, Pipeline, Primaries, Transform,
};
use crate::image_transforms::transfer_functions::Transfer;



pub  fn decode_heic_e_domain(
    name: &PathBuf,
) -> Result<(Option<ColorInfo>, ImageArray), Box<dyn std::error::Error>> {

    let data = fs::read(&name)?;


    let decoded = decode(&data).expect("cannot decode");
    let pixc = decoded.bit_depth_chroma;
    let pixy = decoded.bit_depth_luma;
    println!("Bit depth chroma:{pixc:?}, bit depth luma:{pixy:?}");

    let image = decoded.to_rgb16().expect("cannot convert to RGB16");

    let color_info = decoded.metadata.color_info;

    let width = image.width;
    let height = image.height;

    let mut r = Vec::with_capacity(width * height);
    let mut g = Vec::with_capacity(width * height);
    let mut b = Vec::with_capacity(width * height);

    for pixel in image.data.chunks_exact(3) {
        r.push(pixel[0] as f32 / 65535.0);
        g.push(pixel[1] as f32 / 65535.0);
        b.push(pixel[2] as f32 / 65535.0);
    }


    let rgb = triplet2numrs2(width, height, &r, &g, &b);

    Ok((color_info, rgb))


}


pub fn decode_heic_o_domain(
    name: &PathBuf,
) -> Result<(ImageArray, Option<u16>), Box<dyn std::error::Error>> {
    
    let (color_info, yuv) = decode_heic_e_domain(name)?;
    let source_transfer = color_info
        .as_ref()
        .map(|info| info.transfer_characteristics);


    let conv = Conversions::new(&BT709, &BT2020)?;
    let pipeline = Pipeline::new();
    if color_info.is_none() {
        let pipeline = pipeline
            .then(Transfer::Srgb.eotf())
            .then(conv.rgb_to_rgb());

        let rgb: ImageArray = pipeline
            .apply(&yuv)
            .expect("YCbCr to RGB conversion failed");

        Ok((rgb, source_transfer))
    } else {
        let info = color_info.as_ref().unwrap();
        println!(
            "Transfer characteristics: {:?}",
            info.transfer_characteristics
        );

        let mut pipeline = match info.transfer_characteristics {
            13 => {
                println!("transfer is sRGB");
                pipeline.then(Transfer::Srgb.eotf())
            }
            16 => pipeline.then(Transfer::Pq.eotf()),

            18 => {
                println!("Transfer is HLG");
                pipeline.then(Transfer::Hlg.eotf())
            }
            _ => {
                println!("Applying 709 transfer as default");
                pipeline.then(Transfer::Srgb.eotf())
            }
        };

        if info.color_primaries != 9 {
            pipeline = pipeline.then(conv.rgb_to_rgb());
        }

        let rgb: ImageArray = pipeline
            .apply(&yuv)
            .expect("YCbCr to RGB conversion failed");

        Ok((rgb, source_transfer))
    }


}

