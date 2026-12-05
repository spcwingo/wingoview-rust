use fv_core::{Error, Image, Result};
use fv_plugin_api::{Codec, DecodeOptions};

pub struct WsqCodec;

impl Codec for WsqCodec {
    fn name(&self) -> &'static str {
        "WSQ"
    }

    fn formats(&self) -> &'static str {
        "WSQ"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        if options.page != 0 {
            return Err(Error::Unsupported("WSQ contains one image".into()));
        }
        let decoded = wsq_codec::decode(input).map_err(|error| Error::Decode(error.to_string()))?;
        let width = u32::try_from(decoded.width)
            .map_err(|_| Error::Decode("WSQ width exceeds the image API".into()))?;
        let height = u32::try_from(decoded.height)
            .map_err(|_| Error::Decode("WSQ height exceeds the image API".into()))?;
        let mut pixels = Vec::with_capacity(decoded.pixels.len() * 4);
        for value in decoded.pixels {
            pixels.extend_from_slice(&[value, value, value, 255]);
        }
        let mut image = Image::new(width, height, pixels)?;
        if let Some(ppi) = decoded.ppi {
            image.set_dpi(Some((ppi, ppi)));
        }
        Ok(image)
    }
}

#[cfg(all(windows, feature = "legacy-export"))]
fv_plugin_api::export_get_plugin_info!("WSQ");

#[cfg(test)]
mod tests {
    use super::*;

    fn fnv1a(bytes: impl Iterator<Item = u8>) -> u64 {
        bytes.fold(0xCBF2_9CE4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
        })
    }

    #[test]
    fn nist_checker_matches_reference_decode_hash() {
        let image = WsqCodec
            .decode(
                include_bytes!("../tests/checker_101x97.wsq"),
                &DecodeOptions::default(),
            )
            .unwrap();
        assert_eq!(image.dimensions(), (101, 97));
        assert_eq!(image.dpi(), None);
        assert!(
            image
                .as_rgba()
                .chunks_exact(4)
                .all(|pixel| pixel[0] == pixel[1] && pixel[1] == pixel[2] && pixel[3] == 255)
        );
        assert_eq!(
            fnv1a(image.as_rgba().chunks_exact(4).map(|pixel| pixel[0])),
            0x3381_3f51_f197_5ea8,
        );
    }

    #[test]
    fn nist_rings_match_reference_hash_and_ppi() {
        let image = WsqCodec
            .decode(
                include_bytes!("../tests/rings_320x288.wsq"),
                &DecodeOptions::default(),
            )
            .unwrap();
        assert_eq!(image.dimensions(), (320, 288));
        assert_eq!(image.dpi(), Some((500, 500)));
        assert_eq!(
            fnv1a(image.as_rgba().chunks_exact(4).map(|pixel| pixel[0])),
            0x6085_0ff0_f7c8_5e04,
        );
    }

    #[test]
    fn invalid_wsq_is_rejected() {
        assert!(
            WsqCodec
                .decode(b"not WSQ", &DecodeOptions::default())
                .is_err()
        );
    }
}
