use fv_core::{Error, Image, Result};
use fv_plugin_api::{Codec, DecodeOptions};
use std::io::Cursor;
use xcf::{Property, PropertyIdentifier, PropertyPayload, Xcf};

pub struct XcfCodec;

impl Codec for XcfCodec {
    fn name(&self) -> &'static str {
        "GIMP XCF"
    }

    fn formats(&self) -> &'static str {
        "XCF"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        if options.page != 0 {
            return Err(Error::Unsupported("XCF contains one canvas".into()));
        }
        if input.len() < 26 || &input[..9] != b"gimp xcf " {
            return Err(Error::Decode("invalid XCF header".into()));
        }
        let color_type = u32::from_be_bytes(input[22..26].try_into().expect("checked header"));
        if color_type != 0 {
            return Err(Error::Unsupported(
                "grayscale and indexed XCF images are not supported by this decoder".into(),
            ));
        }
        let xcf =
            Xcf::load(Cursor::new(input)).map_err(|error| Error::Decode(error.to_string()))?;
        let capacity = (xcf.width() as usize)
            .checked_mul(xcf.height() as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| Error::Decode("XCF canvas allocation size overflow".into()))?;
        let mut pixels = vec![0_u8; capacity];
        for layer in xcf.layers.iter().rev() {
            let visible =
                property_u32(&layer.properties, PropertyIdentifier::PropVisible).unwrap_or(1) != 0;
            if !visible {
                continue;
            }
            if property_u32(&layer.properties, PropertyIdentifier::PropApplyMask).unwrap_or(0) != 0
            {
                return Err(Error::Unsupported(
                    "XCF layer masks are not implemented".into(),
                ));
            }
            let mode = property_u32(&layer.properties, PropertyIdentifier::PropMode).unwrap_or(0);
            if mode != 0 && mode != 28 {
                return Err(Error::Unsupported(format!(
                    "XCF layer blend mode {mode} on '{}'",
                    layer.name
                )));
            }
            let opacity = layer_opacity(&layer.properties);
            let (offset_x, offset_y) = layer_offsets(&layer.properties);
            for y in 0..layer.height {
                let canvas_y = offset_y + y as i32;
                if canvas_y < 0 || canvas_y >= xcf.height() as i32 {
                    continue;
                }
                for x in 0..layer.width {
                    let canvas_x = offset_x + x as i32;
                    if canvas_x < 0 || canvas_x >= xcf.width() as i32 {
                        continue;
                    }
                    let Some(pixel) = layer.pixel(x, y) else {
                        continue;
                    };
                    let index = (canvas_y as usize * xcf.width() as usize + canvas_x as usize) * 4;
                    source_over(&mut pixels[index..index + 4], pixel.0, opacity);
                }
            }
        }
        if !options.allow_alpha {
            let mut flattened = vec![0_u8; capacity];
            for (destination, source) in flattened.chunks_exact_mut(4).zip(pixels.chunks_exact(4)) {
                destination.copy_from_slice(&options.background);
                source_over(destination, source.try_into().expect("RGBA pixel"), 255);
            }
            pixels = flattened;
        }
        let mut image = Image::new(xcf.width(), xcf.height(), pixels)?;
        image.set_dpi(resolution(&xcf.header.properties));
        Ok(image)
    }
}

fn payload(property: &Property) -> Option<&[u8]> {
    match &property.payload {
        PropertyPayload::Unknown(bytes) => Some(bytes),
        _ => None,
    }
}

fn property(properties: &[Property], kind: PropertyIdentifier) -> Option<&[u8]> {
    properties
        .iter()
        .find(|property| property.kind == kind)
        .and_then(payload)
}

fn property_u32(properties: &[Property], kind: PropertyIdentifier) -> Option<u32> {
    let bytes = property(properties, kind)?;
    Some(u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?))
}

fn layer_offsets(properties: &[Property]) -> (i32, i32) {
    let Some(bytes) = property(properties, PropertyIdentifier::PropOffsets) else {
        return (0, 0);
    };
    if bytes.len() < 8 {
        return (0, 0);
    }
    (
        i32::from_be_bytes(bytes[..4].try_into().expect("checked offsets")),
        i32::from_be_bytes(bytes[4..8].try_into().expect("checked offsets")),
    )
}

fn layer_opacity(properties: &[Property]) -> u8 {
    if let Some(bytes) = property(properties, PropertyIdentifier::PropFloatOpacity)
        && let Ok(bytes) = bytes.get(..4).unwrap_or_default().try_into()
    {
        return (f32::from_be_bytes(bytes).clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    property_u32(properties, PropertyIdentifier::PropOpacity)
        .unwrap_or(255)
        .min(255) as u8
}

fn resolution(properties: &[Property]) -> Option<(u32, u32)> {
    let bytes = property(properties, PropertyIdentifier::PropResolution)?;
    if bytes.len() < 8 {
        return None;
    }
    let x = f32::from_be_bytes(bytes[..4].try_into().expect("checked resolution"));
    let y = f32::from_be_bytes(bytes[4..8].try_into().expect("checked resolution"));
    if x.is_finite() && y.is_finite() && x > 0.0 && y > 0.0 {
        Some((x.round() as u32, y.round() as u32))
    } else {
        None
    }
}

fn source_over(destination: &mut [u8], source: [u8; 4], opacity: u8) {
    let source_alpha = (source[3] as u32 * opacity as u32 + 127) / 255;
    let destination_alpha = destination[3] as u32;
    let inverse = 255 - source_alpha;
    let output_alpha = source_alpha + (destination_alpha * inverse + 127) / 255;
    if output_alpha == 0 {
        destination.fill(0);
        return;
    }
    for channel in 0..3 {
        let numerator = source[channel] as u32 * source_alpha * 255
            + destination[channel] as u32 * destination_alpha * inverse;
        destination[channel] = ((numerator + output_alpha * 127) / (output_alpha * 255)) as u8;
    }
    destination[3] = output_alpha.min(255) as u8;
}

#[cfg(all(windows, feature = "legacy-export"))]
fv_plugin_api::export_get_plugin_info!("XCF");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gimp_layers_are_composited_with_offsets_and_opacity() {
        let image = XcfCodec
            .decode(
                include_bytes!("../tests/layers.xcf"),
                &DecodeOptions::default(),
            )
            .unwrap();
        assert_eq!(image.dimensions(), (2, 1));
        assert_eq!(image.as_rgba(), &[255, 127, 127, 255, 255, 255, 255, 255]);
    }

    #[test]
    fn non_rgb_and_invalid_xcf_inputs_are_rejected() {
        assert!(
            XcfCodec
                .decode(b"not XCF", &DecodeOptions::default())
                .is_err()
        );
        let mut grayscale = *b"gimp xcf file\0\x00\x00\x00\x01\x00\x00\x00\x01\x00\x00\x00\x01";
        assert_eq!(grayscale.len(), 26);
        grayscale[22..26].copy_from_slice(&1_u32.to_be_bytes());
        assert!(
            XcfCodec
                .decode(&grayscale, &DecodeOptions::default())
                .is_err()
        );
    }
}
