use dicom_pixeldata::PixelDecoder;
use fv_core::{Error, Image, Result};
use fv_plugin_api::{Codec, DecodeOptions};
use std::io::Cursor;

pub struct DicomCodec;

impl Codec for DicomCodec {
    fn name(&self) -> &'static str {
        "DICOM"
    }

    fn formats(&self) -> &'static str {
        "DCM DICOM"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        let object = dicom_object::OpenFileOptions::new()
            .from_reader(Cursor::new(input))
            .map_err(|error| Error::Decode(error.to_string()))?;
        let pixels = object
            .decode_pixel_data()
            .map_err(|error| Error::Decode(error.to_string()))?;
        if options.page >= pixels.number_of_frames() {
            return Err(Error::Invalid(format!(
                "DICOM frame {} is out of range ({} frames)",
                options.page,
                pixels.number_of_frames()
            )));
        }
        let image = pixels
            .to_dynamic_image(options.page)
            .map_err(|error| Error::Decode(error.to_string()))?
            .to_rgba8();
        Image::new(image.width(), image.height(), image.into_raw())
    }
}

#[cfg(all(windows, feature = "legacy-export"))]
fv_plugin_api::export_get_plugin_info!("DCM DICOM");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uncompressed_monochrome_pixels_and_dimensions_are_decoded() {
        let image = DicomCodec
            .decode(
                include_bytes!("../tests/reference.dcm"),
                &DecodeOptions::default(),
            )
            .unwrap();
        assert_eq!(image.dimensions(), (2, 2));
        let expected = [0_u8, 64, 128, 255]
            .into_iter()
            .flat_map(|value| [value, value, value, 255])
            .collect::<Vec<_>>();
        assert_eq!(image.as_rgba(), expected);
    }

    #[test]
    fn absent_frame_and_invalid_data_are_rejected() {
        let input = include_bytes!("../tests/reference.dcm");
        assert!(
            DicomCodec
                .decode(
                    input,
                    &DecodeOptions {
                        page: 1,
                        ..DecodeOptions::default()
                    }
                )
                .is_err()
        );
        assert!(
            DicomCodec
                .decode(b"not DICOM", &DecodeOptions::default())
                .is_err()
        );
    }
}
