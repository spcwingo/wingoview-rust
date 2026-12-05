use flif::Flif;
use fv_core::{Error, Image, Result};
use fv_plugin_api::{Codec, DecodeOptions};

pub struct FlifCodec;

impl Codec for FlifCodec {
    fn name(&self) -> &'static str {
        "FLIF"
    }

    fn formats(&self) -> &'static str {
        "FLIF"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        if options.page != 0 {
            return Err(Error::Unsupported(
                "animated FLIF frame selection is not supported by this decoder".into(),
            ));
        }
        let decoded = Flif::decode(input).map_err(|error| Error::Decode(error.to_string()))?;
        let header = decoded.info().header;
        let channels = header.channels as usize;
        let expected = (header.width as usize)
            .checked_mul(header.height as usize)
            .and_then(|pixels| pixels.checked_mul(channels))
            .ok_or_else(|| Error::Decode("FLIF pixel buffer size overflow".into()))?;
        let raw = decoded.into_raw();
        if raw.len() != expected {
            return Err(Error::Decode(format!(
                "FLIF returned {} bytes; expected {expected}",
                raw.len()
            )));
        }
        let mut pixels = Vec::with_capacity(expected / channels * 4);
        for pixel in raw.chunks_exact(channels) {
            match channels {
                1 => pixels.extend_from_slice(&[pixel[0], pixel[0], pixel[0], 255]),
                3 => pixels.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]),
                4 => pixels.extend_from_slice(pixel),
                _ => unreachable!("FLIF header validated the channel count"),
            }
        }
        let mut image = Image::new(header.width, header.height, pixels)?;
        if !options.allow_alpha {
            for pixel in image.as_rgba_mut().chunks_exact_mut(4) {
                let alpha = pixel[3] as u32;
                for (channel, value) in pixel.iter_mut().enumerate().take(3) {
                    *value = ((*value as u32 * alpha
                        + options.background[channel] as u32
                            * options.background[3] as u32
                            * (255 - alpha)
                            / 255
                        + 127)
                        / 255) as u8;
                }
                pixel[3] = 255;
            }
        }
        Ok(image)
    }
}

#[cfg(all(windows, feature = "legacy-export"))]
fv_plugin_api::export_get_plugin_info!("FLIF");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_flif_matches_reference_dimensions_and_pixels() {
        let image = FlifCodec
            .decode(
                include_bytes!("../tests/reference.flif"),
                &DecodeOptions::default(),
            )
            .unwrap();
        assert_eq!(image.dimensions(), (2, 1));
        assert_eq!(image.as_rgba(), &[0, 0, 0, 255, 255, 255, 255, 255]);
    }

    #[test]
    fn invalid_flif_is_rejected() {
        assert!(
            FlifCodec
                .decode(b"not FLIF", &DecodeOptions::default())
                .is_err()
        );
    }
}
