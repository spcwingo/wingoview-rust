use wv_core::{Error, Image, Result};

pub struct CubeLut {
    size: usize,
    domain_min: [f32; 3],
    domain_max: [f32; 3],
    values: Vec<[f32; 3]>,
}

impl CubeLut {
    pub fn parse(source: &str) -> Result<Self> {
        let mut size = None;
        let mut domain_min = [0.0_f32; 3];
        let mut domain_max = [1.0_f32; 3];
        let mut rows = Vec::new();
        for line in source.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let fields = line.split_whitespace().collect::<Vec<_>>();
            match fields[0] {
                "TITLE" => {}
                "LUT_3D_SIZE" => {
                    if fields.len() != 2 || size.is_some() {
                        return Err(Error::Decode("invalid LUT_3D_SIZE declaration".into()));
                    }
                    let parsed = fields[1]
                        .parse::<usize>()
                        .map_err(|_| Error::Decode("invalid LUT size".into()))?;
                    if !(2..=64).contains(&parsed) {
                        return Err(Error::Unsupported("LUT size must be in 2..64".into()));
                    }
                    size = Some(parsed);
                }
                "DOMAIN_MIN" | "DOMAIN_MAX" => {
                    let values = parse_color(&fields)?;
                    if fields[0] == "DOMAIN_MIN" {
                        domain_min = values;
                    } else {
                        domain_max = values;
                    }
                }
                _ => rows.push(parse_color(&fields)?),
            }
        }
        let size = size.ok_or_else(|| Error::Decode("LUT_3D_SIZE is missing".into()))?;
        let expected = size
            .checked_mul(size)
            .and_then(|value| value.checked_mul(size))
            .ok_or_else(|| Error::Decode("LUT size overflow".into()))?;
        if rows.len() != expected {
            return Err(Error::Decode(format!(
                "LUT contains {} rows; expected {expected}",
                rows.len()
            )));
        }
        for channel in 0..3 {
            if domain_max[channel] <= domain_min[channel] {
                return Err(Error::Decode("LUT domain must be increasing".into()));
            }
        }
        Ok(Self {
            size,
            domain_min,
            domain_max,
            values: rows,
        })
    }

    pub fn apply(&self, image: &Image, intensity: f32) -> Result<Image> {
        if !intensity.is_finite() || !(0.0..=1.0).contains(&intensity) {
            return Err(Error::Invalid("film intensity must be in 0..1".into()));
        }
        let mut output = image.clone();
        for pixel in output.as_rgba_mut().chunks_exact_mut(4) {
            let original = [pixel[0], pixel[1], pixel[2]];
            let transformed = self.sample(original);
            for channel in 0..3 {
                let target = transformed[channel] * 255.0;
                pixel[channel] = (original[channel] as f32
                    + (target - original[channel] as f32) * intensity)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        }
        Ok(output)
    }

    fn sample(&self, rgb: [u8; 3]) -> [f32; 3] {
        let mut coordinates = [0.0_f32; 3];
        for channel in 0..3 {
            let normalized = (rgb[channel] as f32 / 255.0 - self.domain_min[channel])
                / (self.domain_max[channel] - self.domain_min[channel]);
            coordinates[channel] = normalized.clamp(0.0, 1.0) * (self.size - 1) as f32;
        }
        let lower = coordinates.map(|value| value.floor() as usize);
        let upper = lower.map(|value| (value + 1).min(self.size - 1));
        let fraction = coordinates.map(|value| value.fract());
        let mut result = [0.0_f32; 3];
        for blue in 0..2 {
            for green in 0..2 {
                for red in 0..2 {
                    let x = if red == 0 { lower[0] } else { upper[0] };
                    let y = if green == 0 { lower[1] } else { upper[1] };
                    let z = if blue == 0 { lower[2] } else { upper[2] };
                    let weight = if red == 0 {
                        1.0 - fraction[0]
                    } else {
                        fraction[0]
                    } * if green == 0 {
                        1.0 - fraction[1]
                    } else {
                        fraction[1]
                    } * if blue == 0 {
                        1.0 - fraction[2]
                    } else {
                        fraction[2]
                    };
                    let value = self.values[x + y * self.size + z * self.size * self.size];
                    for channel in 0..3 {
                        result[channel] += value[channel] * weight;
                    }
                }
            }
        }
        result.map(|value| value.clamp(0.0, 1.0))
    }
}

/// Load a .cube LUT file
pub fn load_cube(path: &std::path::Path) -> Result<CubeLut> {
    let source = std::fs::read_to_string(path).map_err(|e| Error::Io {
        path: path.to_path_buf(),
        source: e,
    })?;
    CubeLut::parse(&source)
}

/// Apply a loaded cube LUT to an image
pub fn apply_lut(image: &Image, lut: &CubeLut, intensity: f32) -> Result<Image> {
    lut.apply(image, intensity)
}


fn parse_color(fields: &[&str]) -> Result<[f32; 3]> {
    if fields.len() != 3 {
        return Err(Error::Decode("LUT color row must have three values".into()));
    }
    let mut color = [0.0_f32; 3];
    for (index, field) in fields.iter().enumerate() {
        color[index] = field
            .parse::<f32>()
            .map_err(|_| Error::Decode(format!("invalid LUT value {field}")))?;
        if !color[index].is_finite() {
            return Err(Error::Decode("LUT values must be finite".into()));
        }
    }
    Ok(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity_lut() -> String {
        let mut source = String::from("LUT_3D_SIZE 2\n");
        for blue in 0..2 {
            for green in 0..2 {
                for red in 0..2 {
                    source.push_str(&format!("{red} {green} {blue}\n"));
                }
            }
        }
        source
    }

    #[test]
    fn identity_lut_preserves_colors_within_rounding() {
        let lut = CubeLut::parse(&identity_lut()).unwrap();
        let image = Image::new(2, 1, vec![0, 64, 128, 255, 255, 192, 32, 128]).unwrap();
        let transformed = lut.apply(&image, 1.0).unwrap();
        assert_eq!(transformed, image);
    }

    #[test]
    fn solid_lut_and_intensity_blend_pixels() {
        let source = "LUT_3D_SIZE 2\n".to_owned() + &"1 0 0\n".repeat(8);
        let lut = CubeLut::parse(&source).unwrap();
        let image = Image::solid(1, 1, [100, 100, 100, 255]).unwrap();
        assert_eq!(
            lut.apply(&image, 0.5).unwrap().as_rgba(),
            &[178, 50, 50, 255]
        );
    }

    #[test]
    fn malformed_luts_are_rejected() {
        assert!(CubeLut::parse("LUT_3D_SIZE 2\n0 0 0\n").is_err());
        assert!(CubeLut::parse("LUT_3D_SIZE 2\nDOMAIN_MIN 1 1 1\nDOMAIN_MAX 0 0 0\n").is_err());
    }
}
