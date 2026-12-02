use wv_core::{Error, Image, Result};
use std::collections::VecDeque;

mod text;

pub use text::{TextFontFamily, TextStyle, draw_text};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Brush {
    pub color: [u8; 4],
    /// Diameter in canvas pixels.
    pub size: u32,
}

pub fn draw_line(
    image: &mut Image,
    start: (i32, i32),
    end: (i32, i32),
    brush: Brush,
) -> Result<()> {
    validate_brush(brush)?;
    raster_line(image, start, end, brush.size, |image, x, y, size| {
        draw_disc(image, x, y, size, |image, x, y| {
            blend_clipped(image, x, y, brush.color);
        });
    })?;
    Ok(())
}

/// Erase a line to transparent pixels using the same deterministic raster as the brush.
pub fn erase_line(image: &mut Image, start: (i32, i32), end: (i32, i32), size: u32) -> Result<()> {
    validate_brush(Brush {
        color: [0; 4],
        size,
    })?;
    raster_line(image, start, end, size, |image, x, y, size| {
        draw_disc(image, x, y, size, |image, x, y| {
            if x >= 0 && y >= 0 && x < image.width() as i32 && y < image.height() as i32 {
                let index = (y as usize * image.width() as usize + x as usize) * 4;
                image.as_rgba_mut()[index..index + 4].fill(0);
            }
        });
    })?;
    Ok(())
}

/// Sample an sRGBA pixel for the color-picker tool without modifying the image.
pub fn pick_color(image: &Image, point: (i32, i32)) -> Result<[u8; 4]> {
    if point.0 < 0
        || point.1 < 0
        || point.0 >= image.width() as i32
        || point.1 >= image.height() as i32
    {
        return Err(Error::Invalid(
            "color-picker origin is outside the image".into(),
        ));
    }
    let index = (point.1 as usize * image.width() as usize + point.0 as usize) * 4;
    Ok(image.as_rgba()[index..index + 4]
        .try_into()
        .expect("RGBA pixel"))
}

fn raster_line(
    image: &mut Image,
    start: (i32, i32),
    end: (i32, i32),
    size: u32,
    mut plot: impl FnMut(&mut Image, i64, i64, u32),
) -> Result<()> {
    let (mut x0, mut y0) = (i64::from(start.0), i64::from(start.1));
    let (x1, y1) = (i64::from(end.0), i64::from(end.1));
    let dx = (x1 - x0).abs();
    let dy = -(y1 - y0).abs();
    if dx.max(-dy) > 1_000_000 {
        return Err(Error::Invalid(
            "paint line exceeds one million steps".into(),
        ));
    }
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut error = dx + dy;
    loop {
        plot(image, x0, y0, size);
        if x0 == x1 && y0 == y1 {
            break;
        }
        let doubled = 2 * error;
        if doubled >= dy {
            error += dy;
            x0 += sx;
        }
        if doubled <= dx {
            error += dx;
            y0 += sy;
        }
    }
    Ok(())
}

pub fn fill_rectangle(
    image: &mut Image,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    color: [u8; 4],
) -> Result<()> {
    if width == 0 || height == 0 {
        return Err(Error::Invalid("paint rectangle must be nonempty".into()));
    }
    let left = x.max(0) as u32;
    let top = y.max(0) as u32;
    let right = (i64::from(x) + i64::from(width)).clamp(0, i64::from(image.width())) as u32;
    let bottom = (i64::from(y) + i64::from(height)).clamp(0, i64::from(image.height())) as u32;
    for canvas_y in top..bottom {
        for canvas_x in left..right {
            blend(image, canvas_x, canvas_y, color);
        }
    }
    Ok(())
}

pub fn draw_rectangle(
    image: &mut Image,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    brush: Brush,
) -> Result<()> {
    if width == 0 || height == 0 {
        return Err(Error::Invalid("paint rectangle must be nonempty".into()));
    }
    let right = (i64::from(x) + i64::from(width) - 1)
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let bottom = (i64::from(y) + i64::from(height) - 1)
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    draw_line(image, (x, y), (right, y), brush)?;
    draw_line(image, (right, y), (right, bottom), brush)?;
    draw_line(image, (right, bottom), (x, bottom), brush)?;
    draw_line(image, (x, bottom), (x, y), brush)
}

pub fn draw_ellipse(
    image: &mut Image,
    center: (i32, i32),
    radii: (u32, u32),
    brush: Brush,
) -> Result<()> {
    validate_brush(brush)?;
    if radii.0 == 0 || radii.1 == 0 {
        return Err(Error::Invalid("ellipse radii must be positive".into()));
    }
    let rx = radii.0 as f64;
    let ry = radii.1 as f64;
    let border = (brush.size as f64 / 2.0).max(0.5);
    let margin = border.ceil() as i32;
    let left = center
        .0
        .saturating_sub(radii.0 as i32)
        .saturating_sub(margin);
    let right = center
        .0
        .saturating_add(radii.0 as i32)
        .saturating_add(margin);
    let top = center
        .1
        .saturating_sub(radii.1 as i32)
        .saturating_sub(margin);
    let bottom = center
        .1
        .saturating_add(radii.1 as i32)
        .saturating_add(margin);
    for y in top..=bottom {
        for x in left..=right {
            let nx = (x - center.0) as f64 / rx;
            let ny = (y - center.1) as f64 / ry;
            let distance = (nx * nx + ny * ny).sqrt();
            let edge_distance = (distance - 1.0).abs() * rx.min(ry);
            if edge_distance <= border {
                blend_clipped(image, x, y, brush.color);
            }
        }
    }
    Ok(())
}

pub fn flood_fill(
    image: &mut Image,
    start: (i32, i32),
    color: [u8; 4],
    tolerance: u8,
) -> Result<()> {
    if start.0 < 0
        || start.1 < 0
        || start.0 >= image.width() as i32
        || start.1 >= image.height() as i32
    {
        return Err(Error::Invalid(
            "flood-fill origin is outside the image".into(),
        ));
    }
    let width = image.width() as usize;
    let height = image.height() as usize;
    let start_index = (start.1 as usize * width + start.0 as usize) * 4;
    let original = image.as_rgba()[start_index..start_index + 4].to_owned();
    let mut visited = vec![false; width * height];
    let mut queue = VecDeque::from([(start.0 as u32, start.1 as u32)]);
    visited[start.1 as usize * width + start.0 as usize] = true;
    while let Some((x, y)) = queue.pop_front() {
        let index = (y as usize * width + x as usize) * 4;
        if !within_tolerance(&image.as_rgba()[index..index + 4], &original, tolerance) {
            continue;
        }
        blend(image, x, y, color);
        for (nx, ny) in [
            (x.wrapping_sub(1), y),
            (x + 1, y),
            (x, y.wrapping_sub(1)),
            (x, y + 1),
        ] {
            if nx < image.width() && ny < image.height() {
                let next = ny as usize * width + nx as usize;
                if !visited[next] {
                    visited[next] = true;
                    queue.push_back((nx, ny));
                }
            }
        }
    }
    Ok(())
}

fn validate_brush(brush: Brush) -> Result<()> {
    if brush.size == 0 {
        Err(Error::Invalid("brush size must be positive".into()))
    } else {
        Ok(())
    }
}

fn draw_disc(
    image: &mut Image,
    x: i64,
    y: i64,
    size: u32,
    mut plot: impl FnMut(&mut Image, i32, i32),
) {
    let radius = (size as f64 / 2.0).max(0.5);
    let margin = radius.ceil() as i64;
    for sample_y in y - margin..=y + margin {
        for sample_x in x - margin..=x + margin {
            let dx = sample_x - x;
            let dy = sample_y - y;
            if (dx * dx + dy * dy) as f64 <= radius * radius {
                plot(image, sample_x as i32, sample_y as i32);
            }
        }
    }
}

fn blend_clipped(image: &mut Image, x: i32, y: i32, color: [u8; 4]) {
    if x >= 0 && y >= 0 && x < image.width() as i32 && y < image.height() as i32 {
        blend(image, x as u32, y as u32, color);
    }
}

pub(crate) fn blend(image: &mut Image, x: u32, y: u32, color: [u8; 4]) {
    let index = (y as usize * image.width() as usize + x as usize) * 4;
    let destination = &mut image.as_rgba_mut()[index..index + 4];
    let source_alpha = color[3] as u32;
    let destination_alpha = destination[3] as u32;
    let inverse = 255 - source_alpha;
    let output_alpha = source_alpha + (destination_alpha * inverse + 127) / 255;
    if output_alpha == 0 {
        destination.fill(0);
        return;
    }
    for channel in 0..3 {
        let numerator = color[channel] as u32 * source_alpha * 255
            + destination[channel] as u32 * destination_alpha * inverse;
        destination[channel] = ((numerator + output_alpha * 127) / (output_alpha * 255)) as u8;
    }
    destination[3] = output_alpha.min(255) as u8;
}

fn within_tolerance(pixel: &[u8], original: &[u8], tolerance: u8) -> bool {
    pixel
        .iter()
        .zip(original)
        .all(|(left, right)| left.abs_diff(*right) <= tolerance)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipped_line_draws_only_visible_pixels() {
        let mut image = Image::solid(4, 1, [0, 0, 0, 0]).unwrap();
        draw_line(
            &mut image,
            (-2, 0),
            (2, 0),
            Brush {
                color: [255, 0, 0, 255],
                size: 1,
            },
        )
        .unwrap();
        assert_eq!(
            image.as_rgba(),
            &[255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 0, 0, 0, 0,]
        );
    }

    #[test]
    fn rectangle_and_ellipse_have_outlines_not_filled_centers() {
        let mut image = Image::solid(9, 9, [0, 0, 0, 0]).unwrap();
        draw_rectangle(
            &mut image,
            1,
            1,
            7,
            7,
            Brush {
                color: [255, 0, 0, 255],
                size: 1,
            },
        )
        .unwrap();
        assert_eq!(
            image.as_rgba()[4 * 9 * 4 + 4 * 4..4 * 9 * 4 + 4 * 4 + 4],
            [0, 0, 0, 0]
        );
        assert_eq!(
            image.as_rgba()[9 * 4 + 4 * 4..9 * 4 + 4 * 4 + 4],
            [255, 0, 0, 255]
        );
        draw_ellipse(
            &mut image,
            (4, 4),
            (3, 2),
            Brush {
                color: [0, 255, 0, 255],
                size: 1,
            },
        )
        .unwrap();
        assert_eq!(
            image.as_rgba()[4 * 9 * 4 + 4 * 4..4 * 9 * 4 + 4 * 4 + 4],
            [0, 0, 0, 0]
        );
    }

    #[test]
    fn flood_fill_stays_inside_boundaries() {
        let mut image = Image::solid(5, 5, [255, 255, 255, 255]).unwrap();
        draw_rectangle(
            &mut image,
            1,
            1,
            3,
            3,
            Brush {
                color: [0, 0, 0, 255],
                size: 1,
            },
        )
        .unwrap();
        flood_fill(&mut image, (2, 2), [255, 0, 0, 255], 0).unwrap();
        assert_eq!(
            &image.as_rgba()[(2 * 5 + 2) * 4..(2 * 5 + 2) * 4 + 4],
            &[255, 0, 0, 255]
        );
        assert_eq!(&image.as_rgba()[..4], &[255, 255, 255, 255]);
    }

    #[test]
    fn eraser_clears_a_clipped_line_without_touching_other_pixels() {
        let mut image = Image::solid(5, 3, [40, 80, 120, 255]).unwrap();
        erase_line(&mut image, (-1, 1), (3, 1), 1).unwrap();
        for x in 0..4 {
            assert_eq!(
                &image.as_rgba()[(5 + x) * 4..(5 + x) * 4 + 4],
                &[0, 0, 0, 0]
            );
        }
        assert_eq!(&image.as_rgba()[16..20], &[40, 80, 120, 255]);
        assert_eq!(&image.as_rgba()[..4], &[40, 80, 120, 255]);
        assert!(erase_line(&mut image, (0, 0), (1, 1), 0).is_err());
    }

    #[test]
    fn color_picker_returns_exact_rgba_and_rejects_outside_points() {
        let mut image = Image::solid(2, 2, [1, 2, 3, 4]).unwrap();
        image.as_rgba_mut()[4..8].copy_from_slice(&[9, 8, 7, 6]);
        assert_eq!(pick_color(&image, (1, 0)).unwrap(), [9, 8, 7, 6]);
        assert_eq!(image.as_rgba()[4..8], [9, 8, 7, 6]);
        assert!(pick_color(&image, (-1, 0)).is_err());
        assert!(pick_color(&image, (2, 0)).is_err());
    }

    #[test]
    fn invalid_brush_and_fill_origin_are_rejected() {
        let mut image = Image::solid(1, 1, [0, 0, 0, 0]).unwrap();
        assert!(
            draw_line(
                &mut image,
                (0, 0),
                (1, 1),
                Brush {
                    color: [0, 0, 0, 0],
                    size: 0
                }
            )
            .is_err()
        );
        assert!(flood_fill(&mut image, (-1, 0), [0, 0, 0, 0], 0).is_err());
    }
}
