use fv_core::{Error, Image, Result};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    Blur { radius: u32 },
    GaussianBlur { sigma: f64 },
    Sharpen { amount: u8 },
    Median { radius: u32 },
    Pixelize { block: u32 },
    Sepia,
    EdgeDetection,
    Emboss,
    OilPaint { radius: u32, levels: u8 },
    RedEyeReduction { strength: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwapColors {
    Rbg,
    Bgr,
    Brg,
    Grb,
    Gbr,
}

pub fn apply(image: &Image, effect: Effect) -> Result<Image> {
    match effect {
        Effect::Blur { radius } => {
            if radius == 0 {
                return Err(Error::Invalid(
                    "blur radius must be greater than zero".into(),
                ));
            }
            box_blur(image, radius)
        }
        Effect::GaussianBlur { sigma } => gaussian_blur(image, sigma),
        Effect::Sharpen { amount } => {
            if amount == 0 || amount > 100 {
                return Err(Error::Invalid(
                    "sharpen amount must be between 1 and 100".into(),
                ));
            }
            let blurred = gaussian_blur(image, 1.0)?;
            let mut output = image.clone();
            for (target, (original, soft)) in output.as_rgba_mut().chunks_exact_mut(4).zip(
                image
                    .as_rgba()
                    .chunks_exact(4)
                    .zip(blurred.as_rgba().chunks_exact(4)),
            ) {
                for channel in 0..3 {
                    let difference = original[channel] as i32 - soft[channel] as i32;
                    target[channel] =
                        clamp(original[channel] as i32 + difference * amount as i32 / 100);
                }
            }
            Ok(output)
        }
        Effect::Median { radius } => {
            if radius == 0 {
                return Err(Error::Invalid(
                    "median radius must be greater than zero".into(),
                ));
            }
            median(image, radius)
        }
        Effect::Pixelize { block } => {
            if block == 0 {
                return Err(Error::Invalid(
                    "pixelize block must be greater than zero".into(),
                ));
            }
            pixelize(image, block)
        }
        Effect::Sepia => Ok(sepia(image)),
        Effect::EdgeDetection => Ok(convolve(image, [-1, -1, -1, -1, 8, -1, -1, -1, -1], 0)),
        Effect::Emboss => Ok(convolve(image, [-1, -1, 0, -1, 0, 1, 0, 1, 1], 128)),
        Effect::OilPaint { radius, levels } => {
            if radius == 0 || !(2..=64).contains(&levels) {
                return Err(Error::Invalid(
                    "oil paint needs a positive radius and 2..64 levels".into(),
                ));
            }
            Ok(oil_paint(image, radius, levels))
        }
        Effect::RedEyeReduction { strength } => {
            if strength > 100 {
                return Err(Error::Invalid(
                    "red-eye strength must be between 0 and 100".into(),
                ));
            }
            Ok(red_eye(image, strength))
        }
    }
}

pub fn brightness(image: &Image, value: i16) -> Image {
    map_rgb(image, |channel| clamp(channel as i32 + value as i32))
}

pub fn contrast(image: &Image, value: i16) -> Result<Image> {
    if !(-100..=100).contains(&value) {
        return Err(Error::Invalid(
            "contrast must be between -100 and 100".into(),
        ));
    }
    Ok(map_rgb(image, |channel| {
        clamp((channel as i32 - 128) * (100 + value as i32) / 100 + 128)
    }))
}

pub fn gamma(image: &Image, value: f64) -> Result<Image> {
    if !value.is_finite() || value <= 0.0 {
        return Err(Error::Invalid(
            "gamma must be finite and greater than zero".into(),
        ));
    }
    let mut table = [0_u8; 256];
    for (index, entry) in table.iter_mut().enumerate() {
        *entry = ((index as f64 / 255.0).powf(1.0 / value) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8;
    }
    Ok(map_rgb(image, |channel| table[channel as usize]))
}

pub fn auto_contrast(image: &Image) -> Image {
    let mut minimum = [255_u8; 3];
    let mut maximum = [0_u8; 3];
    for pixel in image.as_rgba().chunks_exact(4) {
        for channel in 0..3 {
            minimum[channel] = minimum[channel].min(pixel[channel]);
            maximum[channel] = maximum[channel].max(pixel[channel]);
        }
    }
    let mut output = image.clone();
    for pixel in output.as_rgba_mut().chunks_exact_mut(4) {
        for channel in 0..3 {
            let range = maximum[channel] - minimum[channel];
            if range > 0 {
                pixel[channel] =
                    ((pixel[channel] - minimum[channel]) as u32 * 255 / range as u32) as u8;
            }
        }
    }
    output
}

pub fn swap_colors(image: &Image, mode: SwapColors) -> Image {
    let mut output = image.clone();
    for pixel in output.as_rgba_mut().chunks_exact_mut(4) {
        let original = [pixel[0], pixel[1], pixel[2]];
        let replacement = match mode {
            SwapColors::Rbg => [original[0], original[2], original[1]],
            SwapColors::Bgr => [original[2], original[1], original[0]],
            SwapColors::Brg => [original[2], original[0], original[1]],
            SwapColors::Grb => [original[1], original[0], original[2]],
            SwapColors::Gbr => [original[1], original[2], original[0]],
        };
        pixel[..3].copy_from_slice(&replacement);
    }
    output
}

fn map_rgb(image: &Image, mut operation: impl FnMut(u8) -> u8) -> Image {
    let mut output = image.clone();
    for pixel in output.as_rgba_mut().chunks_exact_mut(4) {
        for channel in pixel.iter_mut().take(3) {
            *channel = operation(*channel);
        }
    }
    output
}

fn box_blur(image: &Image, radius: u32) -> Result<Image> {
    let (width, height) = image.dimensions();
    let stride = width as usize * 4;
    let mut horizontal = vec![0_u8; image.as_rgba().len()];
    for y in 0..height as usize {
        for channel in 0..3 {
            let mut sum = 0_u64;
            let mut count = 0_u64;
            for x in 0..width as usize {
                if x == 0 {
                    for sample in 0..=radius.min(width - 1) as usize {
                        sum += image.as_rgba()[y * stride + sample * 4 + channel] as u64;
                        count += 1;
                    }
                } else {
                    let remove = x as i64 - radius as i64 - 1;
                    if remove >= 0 {
                        sum -= image.as_rgba()[y * stride + remove as usize * 4 + channel] as u64;
                        count -= 1;
                    }
                    let add = x as i64 + radius as i64;
                    if add < width as i64 {
                        sum += image.as_rgba()[y * stride + add as usize * 4 + channel] as u64;
                        count += 1;
                    }
                }
                horizontal[y * stride + x * 4 + channel] = (sum / count) as u8;
            }
        }
        for x in 0..width as usize {
            horizontal[y * stride + x * 4 + 3] = image.as_rgba()[y * stride + x * 4 + 3];
        }
    }
    let source = horizontal;
    let mut output = source.clone();
    for y in 0..height as usize {
        for x in 0..width as usize {
            for channel in 0..3 {
                let mut sum = 0_u64;
                let mut count = 0_u64;
                let start = (y as i64 - radius as i64).max(0) as usize;
                let end = (y as i64 + radius as i64).min(height as i64 - 1) as usize;
                for sample in start..=end {
                    sum += source[sample * stride + x * 4 + channel] as u64;
                    count += 1;
                }
                output[y * stride + x * 4 + channel] = (sum / count) as u8;
            }
        }
    }
    Image::new(width, height, output)
}

fn gaussian_blur(image: &Image, sigma: f64) -> Result<Image> {
    if !sigma.is_finite() || sigma <= 0.0 || sigma > 100.0 {
        return Err(Error::Invalid(
            "Gaussian sigma must be finite and in 0..100".into(),
        ));
    }
    let radius = (sigma * 3.0).ceil() as i32;
    let mut kernel = Vec::with_capacity((radius * 2 + 1) as usize);
    let mut sum = 0.0;
    for offset in -radius..=radius {
        let weight = (-((offset * offset) as f64) / (2.0 * sigma * sigma)).exp();
        kernel.push(weight);
        sum += weight;
    }
    for weight in &mut kernel {
        *weight /= sum;
    }
    let (width, height) = image.dimensions();
    let stride = width as usize * 4;
    let mut intermediate = vec![0_u8; image.as_rgba().len()];
    for y in 0..height as usize {
        for x in 0..width as usize {
            for channel in 0..4 {
                let mut value = 0.0;
                for (index, weight) in kernel.iter().enumerate() {
                    let sample = (x as i64 + index as i64 - radius as i64)
                        .clamp(0, width as i64 - 1) as usize;
                    value += image.as_rgba()[y * stride + sample * 4 + channel] as f64 * weight;
                }
                intermediate[y * stride + x * 4 + channel] = value.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    let mut output = vec![0_u8; intermediate.len()];
    for y in 0..height as usize {
        for x in 0..width as usize {
            for channel in 0..4 {
                let mut value = 0.0;
                for (index, weight) in kernel.iter().enumerate() {
                    let sample = (y as i64 + index as i64 - radius as i64)
                        .clamp(0, height as i64 - 1) as usize;
                    value += intermediate[sample * stride + x * 4 + channel] as f64 * weight;
                }
                output[y * stride + x * 4 + channel] = value.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Image::new(width, height, output)
}

fn median(image: &Image, radius: u32) -> Result<Image> {
    let (width, height) = image.dimensions();
    let stride = width as usize * 4;
    let mut output = image.clone();
    for y in 0..height as i64 {
        for x in 0..width as i64 {
            let mut histograms = [[0_u32; 256]; 3];
            let mut count = 0_u32;
            for sample_y in (y - radius as i64).max(0)..=(y + radius as i64).min(height as i64 - 1)
            {
                for sample_x in
                    (x - radius as i64).max(0)..=(x + radius as i64).min(width as i64 - 1)
                {
                    let offset = sample_y as usize * stride + sample_x as usize * 4;
                    for (channel, histogram) in histograms.iter_mut().enumerate() {
                        histogram[image.as_rgba()[offset + channel] as usize] += 1;
                    }
                    count += 1;
                }
            }
            for (channel, histogram) in histograms.iter().enumerate() {
                let mut cumulative = 0_u32;
                let median = histogram
                    .iter()
                    .position(|frequency| {
                        cumulative += *frequency;
                        cumulative * 2 >= count
                    })
                    .expect("nonempty median window") as u8;
                output.as_rgba_mut()[y as usize * stride + x as usize * 4 + channel] = median;
            }
        }
    }
    Ok(output)
}

fn pixelize(image: &Image, block: u32) -> Result<Image> {
    let (width, height) = image.dimensions();
    let stride = width as usize * 4;
    let mut output = image.clone();
    for start_y in (0..height).step_by(block as usize) {
        for start_x in (0..width).step_by(block as usize) {
            let end_x = start_x.saturating_add(block).min(width);
            let end_y = start_y.saturating_add(block).min(height);
            let mut sum = [0_u64; 3];
            let mut count = 0_u64;
            for y in start_y..end_y {
                for x in start_x..end_x {
                    for (channel, total) in sum.iter_mut().enumerate() {
                        *total +=
                            image.as_rgba()[y as usize * stride + x as usize * 4 + channel] as u64;
                    }
                    count += 1;
                }
            }
            for y in start_y..end_y {
                for x in start_x..end_x {
                    for (channel, total) in sum.iter().enumerate() {
                        output.as_rgba_mut()[y as usize * stride + x as usize * 4 + channel] =
                            (*total / count) as u8;
                    }
                }
            }
        }
    }
    Ok(output)
}

fn sepia(image: &Image) -> Image {
    map_rgb_with_index(image, |channel, index, pixel| {
        let red = pixel[0] as f64;
        let green = pixel[1] as f64;
        let blue = pixel[2] as f64;
        let value = match index {
            0 => 0.393 * red + 0.769 * green + 0.189 * blue,
            1 => 0.349 * red + 0.686 * green + 0.168 * blue,
            _ => 0.272 * red + 0.534 * green + 0.131 * blue,
        };
        let _ = channel;
        value.round().clamp(0.0, 255.0) as u8
    })
}

fn map_rgb_with_index(image: &Image, mut operation: impl FnMut(u8, usize, &[u8]) -> u8) -> Image {
    let mut output = image.clone();
    for pixel in output.as_rgba_mut().chunks_exact_mut(4) {
        let original = [pixel[0], pixel[1], pixel[2], pixel[3]];
        for channel in 0..3 {
            pixel[channel] = operation(original[channel], channel, &original);
        }
    }
    output
}

fn convolve(image: &Image, kernel: [i32; 9], bias: i32) -> Image {
    let mut output = image.clone();
    let (width, height) = image.dimensions();
    let stride = width as usize * 4;
    for y in 0..height as i64 {
        for x in 0..width as i64 {
            for channel in 0..3 {
                let mut sum = bias;
                for ky in -1_i64..=1 {
                    for kx in -1_i64..=1 {
                        let sample_x = (x + kx).clamp(0, width as i64 - 1) as usize;
                        let sample_y = (y + ky).clamp(0, height as i64 - 1) as usize;
                        let weight = kernel[((ky + 1) * 3 + kx + 1) as usize];
                        sum += weight
                            * image.as_rgba()[sample_y * stride + sample_x * 4 + channel] as i32;
                    }
                }
                output.as_rgba_mut()[y as usize * stride + x as usize * 4 + channel] = clamp(sum);
            }
        }
    }
    output
}

fn oil_paint(image: &Image, radius: u32, levels: u8) -> Image {
    let mut output = image.clone();
    let (width, height) = image.dimensions();
    let stride = width as usize * 4;
    for y in 0..height as i64 {
        for x in 0..width as i64 {
            let mut frequencies = [0_u32; 64];
            let mut sums = [[0_u32; 3]; 64];
            for sample_y in (y - radius as i64).max(0)..=(y + radius as i64).min(height as i64 - 1)
            {
                for sample_x in
                    (x - radius as i64).max(0)..=(x + radius as i64).min(width as i64 - 1)
                {
                    let offset = sample_y as usize * stride + sample_x as usize * 4;
                    let pixel = &image.as_rgba()[offset..offset + 4];
                    let intensity = (pixel[0] as u32 + pixel[1] as u32 + pixel[2] as u32) / 3;
                    let bin = (intensity * levels as u32 / 256) as usize;
                    frequencies[bin] += 1;
                    for (channel, total) in sums[bin].iter_mut().enumerate() {
                        *total += pixel[channel] as u32;
                    }
                }
            }
            let bin = (0..levels as usize)
                .max_by_key(|bin| frequencies[*bin])
                .expect("nonempty oil-paint window");
            for (channel, total) in sums[bin].iter().enumerate() {
                output.as_rgba_mut()[y as usize * stride + x as usize * 4 + channel] =
                    (*total / frequencies[bin]) as u8;
            }
        }
    }
    output
}

fn red_eye(image: &Image, strength: u8) -> Image {
    map_rgb_with_index(image, |channel, index, pixel| {
        if index != 0
            || pixel[0] as u16 <= pixel[1] as u16 * 3 / 2
            || pixel[0] as u16 <= pixel[2] as u16 * 3 / 2
        {
            return channel;
        }
        let target = (pixel[1] as u16 + pixel[2] as u16) / 2;
        ((channel as u32 * (100 - strength) as u32 + target as u32 * strength as u32) / 100) as u8
    })
}

fn clamp(value: i32) -> u8 {
    value.clamp(0, 255) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image() -> Image {
        Image::new(2, 1, vec![100, 20, 10, 77, 0, 100, 200, 201]).unwrap()
    }

    #[test]
    fn all_effects_preserve_alpha_on_one_pixel() {
        let source = Image::new(1, 1, vec![100, 20, 10, 77]).unwrap();
        let effects = [
            Effect::Blur { radius: 1 },
            Effect::GaussianBlur { sigma: 1.0 },
            Effect::Sharpen { amount: 50 },
            Effect::Median { radius: 1 },
            Effect::Pixelize { block: 2 },
            Effect::Sepia,
            Effect::EdgeDetection,
            Effect::Emboss,
            Effect::OilPaint {
                radius: 1,
                levels: 8,
            },
            Effect::RedEyeReduction { strength: 100 },
        ];
        for effect in effects {
            assert_eq!(apply(&source, effect).unwrap().as_rgba()[3], 77);
        }
    }

    #[test]
    fn invalid_parameters_are_rejected() {
        assert!(apply(&image(), Effect::Blur { radius: 0 }).is_err());
        assert!(apply(&image(), Effect::GaussianBlur { sigma: f64::NAN }).is_err());
        assert!(apply(&image(), Effect::Pixelize { block: 0 }).is_err());
        assert!(apply(&image(), Effect::Sharpen { amount: 101 }).is_err());
        assert!(contrast(&image(), 101).is_err());
        assert!(gamma(&image(), 0.0).is_err());
    }

    #[test]
    fn brightness_contrast_and_gamma_preserve_alpha() {
        assert_eq!(
            brightness(&image(), 10).as_rgba(),
            &[110, 30, 20, 77, 10, 110, 210, 201]
        );
        assert_eq!(
            contrast(&image(), -100).unwrap().as_rgba(),
            &[128, 128, 128, 77, 128, 128, 128, 201]
        );
        assert_eq!(gamma(&image(), 1.0).unwrap(), image());
    }

    #[test]
    fn sepia_and_swap_use_expected_channels() {
        let source = Image::new(1, 1, vec![100, 50, 25, 88]).unwrap();
        assert_eq!(
            swap_colors(&source, SwapColors::Bgr).as_rgba(),
            &[25, 50, 100, 88]
        );
        assert_eq!(sepia(&source).as_rgba(), &[82, 73, 57, 88]);
    }

    #[test]
    fn pixelize_uses_block_average_but_keeps_original_alpha() {
        let output = apply(&image(), Effect::Pixelize { block: 2 }).unwrap();
        assert_eq!(output.as_rgba(), &[50, 60, 105, 77, 50, 60, 105, 201]);
    }

    #[test]
    fn convolution_is_deterministic_at_borders() {
        let first = apply(&image(), Effect::EdgeDetection).unwrap();
        let second = apply(&image(), Effect::EdgeDetection).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.as_rgba()[3], 77);
    }
}
