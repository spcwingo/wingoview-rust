use fv_core::{Error, Image, LoadOptions, Result};
use fv_plugin_api::{Codec, DecodeOptions};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

pub struct PdfCodec;

impl Codec for PdfCodec {
    fn name(&self) -> &'static str {
        "PDF"
    }

    fn formats(&self) -> &'static str {
        "PDF"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        let pdf = Pdf::new(input.to_vec()).map_err(|error| Error::Decode(format!("{error:?}")))?;
        let page = pdf.pages().get(options.page as usize).ok_or_else(|| {
            Error::Invalid(format!(
                "PDF page {} is out of range ({} pages)",
                options.page,
                pdf.pages().len()
            ))
        })?;
        let pixmap = hayro::render(
            page,
            &RenderCache::new(),
            &InterpreterSettings::default(),
            &RenderSettings::default(),
            &PixmapSettings {
                bg_color: WHITE,
                ..PixmapSettings::default()
            },
        );
        let png = pixmap
            .into_png()
            .map_err(|error| Error::Decode(error.to_string()))?;
        fv_core::decode_with_options(
            &png,
            &LoadOptions {
                page: 0,
                allow_alpha: options.allow_alpha,
                background: options.background,
            },
        )
    }
}

#[cfg(all(windows, feature = "legacy-export"))]
fv_plugin_api::export_get_plugin_info!("PDF");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_writer_pages_render_with_correct_pixels() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("iv-pdf-{}-{nonce}.pdf", std::process::id()));
        let first = Image::solid(2, 1, [255, 0, 0, 255]).unwrap();
        let second = Image::solid(3, 2, [0, 0, 255, 255]).unwrap();
        fv_document::write_pdf(&path, &[first, second]).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let first = PdfCodec.decode(&bytes, &DecodeOptions::default()).unwrap();
        let second = PdfCodec
            .decode(
                &bytes,
                &DecodeOptions {
                    page: 1,
                    ..DecodeOptions::default()
                },
            )
            .unwrap();
        assert_eq!(first.dimensions(), (2, 1));
        assert_eq!(second.dimensions(), (3, 2));
        assert_eq!(&first.as_rgba()[..4], &[255, 0, 0, 255]);
        assert_eq!(&second.as_rgba()[..4], &[0, 0, 255, 255]);
        assert!(
            PdfCodec
                .decode(
                    &bytes,
                    &DecodeOptions {
                        page: 2,
                        ..DecodeOptions::default()
                    }
                )
                .is_err()
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn invalid_pdf_is_rejected() {
        assert!(
            PdfCodec
                .decode(b"not PDF", &DecodeOptions::default())
                .is_err()
        );
    }
}
