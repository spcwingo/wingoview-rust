use fv_core::{Error, Image, Result};
use fv_plugin_api::{Codec, DecodeOptions, EncodeOptions};
use oxideav_jpeg2000::Container;

pub struct Jp2Codec;
pub struct J2kCodec;

impl Codec for Jp2Codec {
    fn name(&self) -> &'static str {
        "JPEG 2000 JP2"
    }

    fn formats(&self) -> &'static str {
        "JP2"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        decode(input, options)
    }

    fn encode(&self, image: &Image, options: &EncodeOptions) -> Result<Vec<u8>> {
        encode(image, options, Container::Jp2)
    }
}

impl Codec for J2kCodec {
    fn name(&self) -> &'static str {
        "JPEG 2000 codestream"
    }

    fn formats(&self) -> &'static str {
        "J2K J2C JPC"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        decode(input, options)
    }

    fn encode(&self, image: &Image, options: &EncodeOptions) -> Result<Vec<u8>> {
        encode(image, options, Container::J2k)
    }
}

fn decode(input: &[u8], options: &DecodeOptions) -> Result<Image> {
    if options.page != 0 {
        return Err(Error::Unsupported("JPEG 2000 contains one image".into()));
    }
    let image =
        oxideav_jpeg2000::decode_rgba8(input).map_err(|error| Error::Decode(error.to_string()))?;
    Image::new(image.width, image.height, image.data)
}

fn encode(image: &Image, options: &EncodeOptions, container: Container) -> Result<Vec<u8>> {
    let mut encoder = oxideav_jpeg2000::EncodeOptions::default();
    if !options.lossless {
        encoder = encoder.with_lossy(6);
    }
    encoder.container = container;
    oxideav_jpeg2000::encode_rgba8(image.width(), image.height(), image.as_rgba(), &encoder)
        .map_err(|error| Error::Encode(error.to_string()))
}

#[cfg(all(windows, feature = "legacy-export"))]
fv_plugin_api::export_get_plugin_info!("JP2 J2K J2C JPC");

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK_WHITE: &[u8] = &[0, 0, 0, 255, 255, 255, 255, 255];

    #[test]
    fn openjpeg_jp2_fixture_matches_reference_pixels() {
        let image = Jp2Codec
            .decode(
                include_bytes!("../tests/reference.jp2"),
                &DecodeOptions::default(),
            )
            .unwrap();
        assert_eq!(image.dimensions(), (2, 1));
        assert_eq!(image.as_rgba(), BLACK_WHITE);
    }

    #[test]
    fn openjpeg_raw_codestream_fixture_matches_reference_pixels() {
        let image = J2kCodec
            .decode(
                include_bytes!("../tests/reference.j2k"),
                &DecodeOptions::default(),
            )
            .unwrap();
        assert_eq!(image.dimensions(), (2, 1));
        assert_eq!(image.as_rgba(), BLACK_WHITE);
    }

    #[test]
    fn lossless_jp2_and_j2k_preserve_alpha_and_pixels() {
        let image = Image::new(2, 1, vec![10, 20, 30, 40, 200, 150, 100, 255]).unwrap();
        for encoded in [
            Jp2Codec.encode(&image, &EncodeOptions::default()).unwrap(),
            J2kCodec.encode(&image, &EncodeOptions::default()).unwrap(),
        ] {
            let decoded = decode(&encoded, &DecodeOptions::default()).unwrap();
            assert_eq!(decoded, image);
        }
    }

    #[test]
    fn invalid_jpeg2000_is_rejected() {
        assert!(decode(b"not JPEG 2000", &DecodeOptions::default()).is_err());
    }
}
