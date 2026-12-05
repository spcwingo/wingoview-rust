use fv_core::{Error, Image, Result};
use moxcms::{ColorProfile, Layout, TransformOptions};

pub fn convert(image: &Image, source_icc: &[u8], destination_icc: &[u8]) -> Result<Image> {
    let source = ColorProfile::new_from_slice(source_icc)
        .map_err(|error| Error::Invalid(format!("invalid source ICC profile: {error:?}")))?;
    let destination = ColorProfile::new_from_slice(destination_icc)
        .map_err(|error| Error::Invalid(format!("invalid destination ICC profile: {error:?}")))?;
    convert_with_profiles(image, &source, &destination)
}

pub fn convert_to_srgb(image: &Image, source_icc: &[u8]) -> Result<Image> {
    let source = ColorProfile::new_from_slice(source_icc)
        .map_err(|error| Error::Invalid(format!("invalid source ICC profile: {error:?}")))?;
    convert_with_profiles(image, &source, &ColorProfile::new_srgb())
}

fn convert_with_profiles(
    image: &Image,
    source: &ColorProfile,
    destination: &ColorProfile,
) -> Result<Image> {
    let transform = source
        .create_transform_8bit(
            Layout::Rgba,
            destination,
            Layout::Rgba,
            TransformOptions::default(),
        )
        .map_err(|error| Error::Unsupported(format!("ICC transform is unavailable: {error:?}")))?;
    let mut pixels = vec![0_u8; image.as_rgba().len()];
    transform
        .transform(image.as_rgba(), &mut pixels)
        .map_err(|error| Error::Invalid(format!("ICC transform failed: {error:?}")))?;
    let mut output = Image::new(image.width(), image.height(), pixels)?;
    output.set_dpi(image.dpi());
    Ok(output)
}

/// Load an ICC profile from a file and transform the image to sRGB
pub fn transform_image(image: &Image, profile_path: &std::path::Path) -> Result<Image> {
    let profile_data = std::fs::read(profile_path).map_err(|e| Error::Io {
        path: profile_path.to_path_buf(),
        source: e,
    })?;
    convert_to_srgb(image, &profile_data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_to_srgb_preserves_pixels_and_dpi() {
        let mut image = Image::new(2, 1, vec![1, 2, 3, 4, 250, 251, 252, 255]).unwrap();
        image.set_dpi(Some((300, 300)));
        let converted = convert_to_srgb(&image, include_bytes!("../tests/srgb.icc")).unwrap();
        assert_eq!(converted, image);
    }

    #[test]
    fn adobe_rgb_matches_littlecms_reference() {
        let image = Image::solid(1, 1, [128, 64, 32, 255]).unwrap();
        let converted =
            convert_to_srgb(&image, include_bytes!("../tests/AdobeRGB1998.icc")).unwrap();
        for (actual, expected) in converted.as_rgba()[..3].iter().zip([146, 62, 23]) {
            assert!(actual.abs_diff(expected) <= 1, "{actual} vs {expected}");
        }
        assert_eq!(converted.as_rgba()[3], 255);
    }

    #[test]
    fn invalid_profiles_are_rejected() {
        let image = Image::solid(1, 1, [0, 0, 0, 255]).unwrap();
        assert!(convert_to_srgb(&image, b"not ICC").is_err());
    }
}
