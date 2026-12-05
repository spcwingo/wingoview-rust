use djvu_rs::DjVuDocument;
use djvu_rs::djvu_render::{RenderOptions, render_pixmap};
use fv_core::{Error, Image, Result};
use fv_plugin_api::{Codec, DecodeOptions};

pub struct DjvuCodec;

impl Codec for DjvuCodec {
    fn name(&self) -> &'static str {
        "DjVu"
    }

    fn formats(&self) -> &'static str {
        "DJVU DJV"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        let document =
            DjVuDocument::parse(input).map_err(|error| Error::Decode(error.to_string()))?;
        let page = document
            .page(options.page as usize)
            .map_err(|error| Error::Invalid(error.to_string()))?;
        let width = page.width() as u32;
        let height = page.height() as u32;
        let pixmap = render_pixmap(page, &RenderOptions::new(width.max(1), height.max(1)))
            .map_err(|error| Error::Decode(error.to_string()))?;
        let mut image = Image::new(pixmap.width, pixmap.height, pixmap.data)?;
        let dpi = page.dpi() as u32;
        if dpi > 0 {
            image.set_dpi(Some((dpi, dpi)));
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
        Ok(image)
    }
}

#[cfg(all(windows, feature = "legacy-export"))]
fv_plugin_api::export_get_plugin_info!("DJVU DJV");

#[cfg(test)]
mod tests {
    use super::*;
    use djvu_rs::Bitmap;
    use djvu_rs::djvu_encode::{EncodeQuality, PageEncoder};

    #[test]
    fn lossless_bilevel_document_renders_exact_pixels_and_dpi() {
        let mut bitmap = Bitmap::new(2, 2);
        bitmap.set(0, 0, true);
        bitmap.set(1, 1, true);
        let encoded = PageEncoder::from_bitmap(&bitmap)
            .with_dpi(300)
            .with_quality(EncodeQuality::Lossless)
            .encode()
            .unwrap();
        let image = DjvuCodec
            .decode(&encoded, &DecodeOptions::default())
            .unwrap();
        assert_eq!(image.dimensions(), (2, 2));
        assert_eq!(image.dpi(), Some((300, 300)));
        let expected = [0_u8, 255, 255, 0]
            .into_iter()
            .flat_map(|value| [value, value, value, 255])
            .collect::<Vec<_>>();
        assert_eq!(image.as_rgba(), expected);
        assert!(
            DjvuCodec
                .decode(
                    &encoded,
                    &DecodeOptions {
                        page: 1,
                        ..DecodeOptions::default()
                    }
                )
                .is_err()
        );
    }

    #[test]
    fn invalid_djvu_is_rejected() {
        assert!(
            DjvuCodec
                .decode(b"not DjVu", &DecodeOptions::default())
                .is_err()
        );
    }
}
