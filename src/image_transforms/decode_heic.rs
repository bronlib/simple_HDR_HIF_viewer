
use std::fs;
use std::path::PathBuf;

use heic_decoder::{ColorInfo, decode};

use heic_rs::{DecodeOptions, PixelLayout };
use heic_rs::context::Context;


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

/*
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColorInfo {
    pub color_primaries: u16,
    pub transfer_characteristics: u16,
    pub matrix_coefficients: u16,
    pub full_range: bool,
}
*/


pub  fn decode_rs_e_domain(
    name: &PathBuf,
) -> Result<(Option<ColorInfo>, ImageArray), Box<dyn std::error::Error>> {

    let bytes = fs::read(&name)?;


    let ctx = Context::open(&bytes).unwrap();
    let props = ctx.props(ctx.meta.primary).unwrap();

    if let Some(nclx) = props.nclx {
        println!("Primaries: {}", nclx.primaries);
        println!("Transfer: {}", nclx.transfer);
        println!("Matrix: {}", nclx.matrix_code);
        println!("Range: {:?}", nclx.range);


    }
    
    let color_info: Option<ColorInfo> = props.nclx.map(|nclx| ColorInfo {
        color_primaries: nclx.primaries,
        transfer_characteristics: nclx.transfer,
        matrix_coefficients: nclx.matrix_code,
        full_range: nclx.range == heic_rs::Range::Full,
    });

    let options = DecodeOptions::default()
        .with_layout(PixelLayout::Rgb16);

    let image = heic_rs::decode(&bytes, &options)
        .expect("Cannot decode HIF");

    let width = image.width as usize;
    let height = image.height as usize;

    let mut r = Vec::with_capacity(width * height);
    let mut g = Vec::with_capacity(width * height);
    let mut b = Vec::with_capacity(width * height);

    for pixel in image.data.chunks_exact(6) {
        let red   = u16::from_le_bytes([pixel[0], pixel[1]]);
        let green = u16::from_le_bytes([pixel[2], pixel[3]]);
        let blue  = u16::from_le_bytes([pixel[4], pixel[5]]);

        r.push(red as f32 / 65535.0);

        g.push(green as f32 / 65535.0);
        b.push(blue as f32 / 65535.0);
    }


    let rgb = triplet2numrs2(width, height, &r, &g, &b);

    Ok((color_info, rgb))


}


pub fn decode_heic_o_domain(
    name: &PathBuf,
) -> Result<(ImageArray, Option<u16>), Box<dyn std::error::Error>> {

    //let (color_info, rgb) = decode_heic_e_domain(name)?;


    let (color_info, rgb) = decode_rs_e_domain(name)?;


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
            .apply(&rgb)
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
            .apply(&rgb)
            .expect("YCbCr to RGB conversion failed");

        Ok((rgb, source_transfer))
    }


}

