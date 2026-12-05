use fv_core::{Error, Image, Result};
use fv_plugin_api::{Codec, DecodeOptions};

pub struct HdpCodec;

impl Codec for HdpCodec {
    fn name(&self) -> &'static str {
        "JPEG XR"
    }

    fn formats(&self) -> &'static str {
        "JXR WDP HDP"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        if options.page != 0 {
            return Err(Error::Unsupported("JPEG XR contains one image".into()));
        }
        let info = jpeg_xr::probe(input).map_err(|error| Error::Decode(error.to_string()))?;
        let decoded = jpeg_xr::decode_rgba8(input, &jpeg_xr::Limits::default())
            .map_err(|error| Error::Decode(error.to_string()))?;
        let mut image = Image::new(decoded.width, decoded.height, decoded.data)?;
        if decoded.premultiplied {
            for pixel in image.as_rgba_mut().chunks_exact_mut(4) {
                let alpha = pixel[3] as u32;
                if alpha == 0 {
                    pixel[..3].fill(0);
                } else {
                    for channel in &mut pixel[..3] {
                        *channel = ((*channel as u32 * 255 + alpha / 2) / alpha).min(255) as u8;
                    }
                }
            }
        }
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
        if let Some((x, y)) = info.resolution
            && x.is_finite()
            && y.is_finite()
            && x > 0.0
            && y > 0.0
        {
            image.set_dpi(Some((x.round() as u32, y.round() as u32)));
        }
        apply_orientation(image, decoded.orientation)
    }
}

fn apply_orientation(image: Image, orientation: u8) -> Result<Image> {
    match orientation {
        1 => Ok(image),
        2 => Ok(image.flipped_horizontal()),
        3 => Ok(image.flipped_horizontal().flipped_vertical()),
        4 => Ok(image.flipped_vertical()),
        5 => Ok(image.rotate90(true).flipped_horizontal()),
        6 => Ok(image.rotate90(true)),
        7 => Ok(image.rotate90(true).flipped_vertical()),
        8 => Ok(image.rotate90(false)),
        _ => Err(Error::Decode(format!(
            "invalid JPEG XR orientation {orientation}"
        ))),
    }
}

#[cfg(all(windows, feature = "legacy-export"))]
fv_plugin_api::export_get_plugin_info!("JXR WDP HDP");

#[cfg(test)]
mod tests {
    use super::*;
    use fv_core::LoadOptions;

    fn assert_matches_png(jxr: &[u8], png: &[u8]) {
        let actual = HdpCodec.decode(jxr, &DecodeOptions::default()).unwrap();
        let expected = fv_core::decode_with_options(png, &LoadOptions::default()).unwrap();
        assert_eq!(actual.dimensions(), expected.dimensions());
        assert_eq!(actual.as_rgba(), expected.as_rgba());
    }

    #[test]
    fn jxrlib_lossless_bgr_matches_reference() {
        assert_matches_png(
            include_bytes!("../tests/bgr-lossless.jxr"),
            include_bytes!("../tests/bgr-lossless.png"),
        );
    }

    #[test]
    fn jxrlib_alpha_planes_match_reference() {
        assert_matches_png(
            include_bytes!("../tests/alpha-interleaved.jxr"),
            include_bytes!("../tests/alpha-interleaved.png"),
        );
    }

    #[test]
    fn premultiplied_alpha_is_unmultiplied_to_reference() {
        assert_matches_png(
            include_bytes!("../tests/alpha-premultiplied.jxr"),
            include_bytes!("../tests/alpha-premultiplied.png"),
        );
    }

    #[test]
    fn every_exif_orientation_has_the_expected_pixel_order() {
        let colors = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255]];
        let pixels = colors
            .into_iter()
            .flat_map(|rgb| [rgb[0], rgb[1], rgb[2], 255])
            .collect::<Vec<_>>();
        let image = Image::new(2, 2, pixels).unwrap();
        let expected = [
            [0, 1, 2, 3],
            [1, 0, 3, 2],
            [3, 2, 1, 0],
            [2, 3, 0, 1],
            [0, 2, 1, 3],
            [2, 0, 3, 1],
            [3, 1, 2, 0],
            [1, 3, 0, 2],
        ];
        for (index, order) in expected.into_iter().enumerate() {
            let oriented = apply_orientation(image.clone(), index as u8 + 1).unwrap();
            let actual = oriented
                .as_rgba()
                .chunks_exact(4)
                .map(|pixel| {
                    colors
                        .iter()
                        .position(|color| *color == pixel[..3])
                        .unwrap()
                })
                .collect::<Vec<_>>();
            assert_eq!(actual, order, "orientation {}", index + 1);
        }
    }

    #[test]
    fn invalid_jpeg_xr_is_rejected() {
        assert!(
            HdpCodec
                .decode(b"not JPEG XR", &DecodeOptions::default())
                .is_err()
        );
    }
}
