use fv_core::{Error, Image, Result};
use fv_plugin_api::{Codec, DecodeOptions};

pub struct SvgCodec;

#[cfg(all(windows, feature = "legacy-export"))]
fv_plugin_api::export_get_plugin_info!("SVG");

impl Codec for SvgCodec {
    fn name(&self) -> &'static str {
        "SVG"
    }

    fn formats(&self) -> &'static str {
        "SVG"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        if options.page != 0 {
            return Err(Error::Unsupported("SVG contains one image".into()));
        }
        let tree = resvg::usvg::Tree::from_data(input, &resvg::usvg::Options::default())
            .map_err(|error| Error::Decode(error.to_string()))?;
        let size = tree.size().to_int_size();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(size.width(), size.height())
            .ok_or_else(|| Error::Invalid("SVG dimensions are invalid or too large".into()))?;
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::default(),
            &mut pixmap.as_mut(),
        );
        let mut pixels = pixmap.take();
        demultiply(&mut pixels);
        let mut image = Image::new(size.width(), size.height(), pixels)?;
        if !options.allow_alpha {
            composite(&mut image, options.background);
        }
        Ok(image)
    }
}

fn demultiply(pixels: &mut [u8]) {
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = pixel[3] as u32;
        if alpha == 0 {
            pixel[..3].fill(0);
        } else if alpha < 255 {
            for channel in &mut pixel[..3] {
                *channel = ((*channel as u32 * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
}

fn composite(image: &mut Image, background: [u8; 4]) {
    for pixel in image.as_rgba_mut().chunks_exact_mut(4) {
        let alpha = pixel[3] as u32;
        for (channel, value) in pixel.iter_mut().enumerate().take(3) {
            *value = ((*value as u32 * alpha
                + background[channel] as u32 * background[3] as u32 * (255 - alpha) / 255
                + 127)
                / 255) as u8;
        }
        pixel[3] = 255;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_shapes_and_transparency() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="1"><rect width="1" height="1" fill="#ff0000"/></svg>"##;
        let image = SvgCodec.decode(svg, &DecodeOptions::default()).unwrap();
        assert_eq!(image.dimensions(), (2, 1));
        assert_eq!(&image.as_rgba()[..4], &[255, 0, 0, 255]);
        assert_eq!(&image.as_rgba()[4..8], &[0, 0, 0, 0]);
    }

    #[test]
    fn invalid_svg_is_rejected() {
        assert!(
            SvgCodec
                .decode(b"not svg", &DecodeOptions::default())
                .is_err()
        );
    }
}
