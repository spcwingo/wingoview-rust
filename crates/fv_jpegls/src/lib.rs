use fv_core::{Error, Image, Result};
use fv_plugin_api::{Codec, DecodeOptions, EncodeOptions};

pub struct JpegLsCodec;

impl Codec for JpegLsCodec {
    fn name(&self) -> &'static str {
        "JPEG-LS"
    }

    fn formats(&self) -> &'static str {
        "JLS"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        if options.page != 0 {
            return Err(Error::Unsupported("JPEG-LS contains one image".into()));
        }
        let decoded =
            jpegls::decode_image(input).map_err(|error| Error::Decode(error.to_string()))?;
        let count = (decoded.width as usize)
            .checked_mul(decoded.height as usize)
            .ok_or_else(|| Error::Decode("JPEG-LS dimensions overflow".into()))?;
        let components = decoded.components as usize;
        if decoded.samples.len() != count * components {
            return Err(Error::Decode("JPEG-LS sample count mismatch".into()));
        }
        let maximum = (1_u32 << decoded.bits_per_sample) - 1;
        let mut pixels = Vec::with_capacity(count * 4);
        for index in 0..count {
            let sample = |component: usize| -> u8 {
                let value = decoded.samples[component * count + index] as u32;
                ((value * 255 + maximum / 2) / maximum) as u8
            };
            match components {
                1 => {
                    let gray = sample(0);
                    pixels.extend_from_slice(&[gray, gray, gray, 255]);
                }
                3 => pixels.extend_from_slice(&[sample(0), sample(1), sample(2), 255]),
                _ => {
                    return Err(Error::Unsupported(format!(
                        "JPEG-LS component count {components}"
                    )));
                }
            }
        }
        Image::new(decoded.width, decoded.height, pixels)
    }

    fn encode(&self, image: &Image, options: &EncodeOptions) -> Result<Vec<u8>> {
        if image.as_rgba().chunks_exact(4).any(|pixel| pixel[3] != 255) {
            return Err(Error::Unsupported(
                "JPEG-LS alpha encoding is not supported".into(),
            ));
        }
        let count = image.width() as usize * image.height() as usize;
        let mut planar = vec![0_u16; count * 3];
        for (index, pixel) in image.as_rgba().chunks_exact(4).enumerate() {
            planar[index] = pixel[0] as u16;
            planar[count + index] = pixel[1] as u16;
            planar[count * 2 + index] = pixel[2] as u16;
        }
        let mut encoder = jpegls::EncodeOptions::default();
        encoder.near = if options.lossless { 0 } else { 3 };
        encoder.precision = Some(8);
        let mut output = Vec::new();
        jpegls::encode_image(
            &planar,
            image.width(),
            image.height(),
            3,
            &encoder,
            &mut output,
        )
        .map_err(|error| Error::Encode(error.to_string()))?;
        Ok(output)
    }
}

#[cfg(all(windows, feature = "legacy-export"))]
fv_plugin_api::export_get_plugin_info!("JLS");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conformant_rgb_lossless_round_trip_preserves_pixels() {
        let image = Image::new(
            2,
            2,
            vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 12, 34, 56, 255,
            ],
        )
        .unwrap();
        let encoded = JpegLsCodec
            .encode(&image, &EncodeOptions::default())
            .unwrap();
        let decoded = JpegLsCodec
            .decode(&encoded, &DecodeOptions::default())
            .unwrap();
        assert_eq!(decoded, image);
    }

    #[test]
    fn alpha_and_invalid_inputs_are_rejected() {
        let image = Image::solid(1, 1, [1, 2, 3, 4]).unwrap();
        assert!(
            JpegLsCodec
                .encode(&image, &EncodeOptions::default())
                .is_err()
        );
        assert!(
            JpegLsCodec
                .decode(b"not JPEG-LS", &DecodeOptions::default())
                .is_err()
        );
    }
}
