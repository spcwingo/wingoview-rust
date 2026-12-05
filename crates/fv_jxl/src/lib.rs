use fv_core::{Error, Image, Result};
use fv_plugin_api::{Codec, DecodeOptions};
use std::io::Cursor;

pub struct JxlCodec;

impl Codec for JxlCodec {
    fn name(&self) -> &'static str {
        "JPEG XL"
    }

    fn formats(&self) -> &'static str {
        "JXL"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        if options.page != 0 {
            return Err(Error::Unsupported(
                "JPEG XL animation frame selection is not implemented".into(),
            ));
        }
        let decoder = jxl_oxide::integration::JxlDecoder::new(Cursor::new(input))
            .map_err(|error| Error::Decode(error.to_string()))?;
        let image = image::DynamicImage::from_decoder(decoder)
            .map_err(|error| Error::Decode(error.to_string()))?
            .to_rgba8();
        Image::new(image.width(), image.height(), image.into_raw())
    }
}

#[cfg(all(windows, feature = "legacy-export"))]
fv_plugin_api::export_get_plugin_info!("JXL");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_freeview_jxl_matches_original_decoded_pixels() {
        let input = include_bytes!("../tests/original.jxl");
        let image = JxlCodec.decode(input, &DecodeOptions::default()).unwrap();
        assert_eq!(image.dimensions(), (2, 1));
        assert_eq!(image.as_rgba(), &[0, 0, 0, 255, 255, 255, 255, 255],);
    }

    #[test]
    fn invalid_jxl_is_rejected() {
        assert!(
            JxlCodec
                .decode(b"not a JPEG XL", &DecodeOptions::default())
                .is_err()
        );
    }
}
