use std::fs;
use std::path::PathBuf;

use crate::image_transforms::color_transforms::{
    BT709, BT2020, Conversions, DCIP3, Mappings, Pipeline, Primaries, Transform,
};
use heic_decoder::{ColorInfo, decode};

use super::image_array::{ColorError, ImageArray, triplet2numrs2};
use crate::image_transforms::filters::{upsample_420, upsample_422};
use crate::image_transforms::transfer_functions::Transfer;

use crate::image_transforms::decode_heic::decode_heic_o_domain;

pub struct RgbImageNits {
    pub  width: u32,
    pub  height: u32,
    pub  rgba16: Vec<half::f16>,
    pub  source_peak_nits: f32,
}



pub  fn decode_heif2yuv_e_domain(
    name: &PathBuf,
) -> Result<(Option<ColorInfo>, ImageArray), Box<dyn std::error::Error>> {
    let data = fs::read(&name)?;
    let image = decode(&data)?;

    let color_info = image.metadata.color_info;
    println!("color info: {:?}", color_info);

    let width = image.width as usize;
    let height = image.height as usize;
    let divider = if color_info == None {
        255.0f32
    } else {
        let info = color_info.as_ref().unwrap();
        if info.full_range == true {
            1023.0f32
        } else {
            255.0f32
        }
    };

    let y_norm = image
        .y
        .iter()
        .map(|v| *v as f32 / divider)
        .collect::<Vec<f32>>();
    let mut cb_norm = image
        .cb
        .iter()
        .map(|v| *v as f32 / divider)
        .collect::<Vec<f32>>();
    let mut cr_norm = image
        .cr
        .iter()
        .map(|v| *v as f32 / divider)
        .collect::<Vec<f32>>();

    cb_norm.iter_mut().for_each(|v| *v -= 0.5);
    cr_norm.iter_mut().for_each(|v| *v -= 0.5);

    let (cb_full, cr_full) = match image.chroma_format_idc {
        1 => (
            upsample_420(&cb_norm, width / 2, width, height),
            upsample_420(&cr_norm, width / 2, width, height),
        ),
        2 => (
            upsample_422(&cb_norm, width / 2, width, height),
            upsample_422(&cr_norm, width / 2, width, height),
        ),
        3 => (cb_norm.clone(), cr_norm.clone()),
        other => {
            panic!("Unsupported chroma format: {}", other);
        }
    };

    let ycbcr = triplet2numrs2(width, height, &y_norm, &cb_full, &cr_full);

    Ok((color_info, ycbcr))
}

pub fn decode_heif2rgb_o_domain(
    name: &PathBuf,
) -> Result<(ImageArray, Option<u16>), Box<dyn std::error::Error>> {
    let (color_info, yuv) = decode_heif2yuv_e_domain(name)?;
    let source_transfer = color_info
        .as_ref()
        .map(|info| info.transfer_characteristics);

    let conv = Conversions::new(&BT709, &BT2020)?;
    let ycc709 = Mappings::new(&BT709).unwrap();
    let ycc2020 = Mappings::new(&BT2020).unwrap();
    let pipeline = Pipeline::new();

    if color_info.is_none() {
        let pipeline = pipeline
            .then(ycc709.ycbcr_to_rgb())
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
        let mut pipeline = pipeline.then(ycc2020.ycbcr_to_rgb());

        pipeline = match info.transfer_characteristics {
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


pub fn create_decoded_hif( path: &PathBuf)-> Result<RgbImageNits, String>{


    //let (decoded, source_transfer) = decode_heif2rgb_o_domain(&path.to_path_buf()).map_err(|error| error.to_string())?;

    let (decoded, source_transfer) =
        decode_heic_o_domain(&path.to_path_buf()).map_err(|error| error.to_string())?;
    let source_peak_nits: f32 = match source_transfer.unwrap_or(13) {
        16 => 10_000.0, // PQ EOTF output is normalized to 10,000 nits.
        18 => 1_000.0,  // HLG scene-light output is normalized to 1,000 nits here.
        _ => 203.0,     // Treat SDR reference white as 203 nits on HDR outputs.
    };

    let (w, h, rgba16) = decoded.to_half_f16();
    let width:u32 = w as u32;
    let height:u32 = h as u32;
    Ok(RgbImageNits {
        width,
        height,
        rgba16,
        source_peak_nits,
    })
    
}

