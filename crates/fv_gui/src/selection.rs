use eframe::egui::{Pos2, Rect, Vec2};

/// Pixel coordinates with exclusive right and bottom edges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PixelSelection {
    pub(crate) left: u32,
    pub(crate) top: u32,
    pub(crate) right: u32,
    pub(crate) bottom: u32,
}

impl PixelSelection {
    pub(crate) fn width(self) -> u32 {
        self.right - self.left
    }

    pub(crate) fn height(self) -> u32 {
        self.bottom - self.top
    }

    /// Maps a screen-space drag to clamped pixel coordinates. Reversed drags and
    /// endpoints outside the image are supported; empty drags return `None`.
    pub(crate) fn from_screen(
        start: Pos2,
        end: Pos2,
        display: Rect,
        image_width: u32,
        image_height: u32,
    ) -> Option<Self> {
        if image_width == 0
            || image_height == 0
            || display.width() <= 0.0
            || display.height() <= 0.0
            || !start.x.is_finite()
            || !start.y.is_finite()
            || !end.x.is_finite()
            || !end.y.is_finite()
        {
            return None;
        }

        let min = Pos2::new(start.x.min(end.x), start.y.min(end.y));
        let max = Pos2::new(start.x.max(end.x), start.y.max(end.y));
        let width = image_width as f32;
        let height = image_height as f32;
        let left = (((min.x - display.left()) / display.width()) * width)
            .floor()
            .clamp(0.0, width) as u32;
        let top = (((min.y - display.top()) / display.height()) * height)
            .floor()
            .clamp(0.0, height) as u32;
        let right = (((max.x - display.left()) / display.width()) * width)
            .ceil()
            .clamp(0.0, width) as u32;
        let bottom = (((max.y - display.top()) / display.height()) * height)
            .ceil()
            .clamp(0.0, height) as u32;

        (right > left && bottom > top).then_some(Self {
            left,
            top,
            right,
            bottom,
        })
    }

    pub(crate) fn to_screen(self, display: Rect, image_width: u32, image_height: u32) -> Rect {
        let x = display.width() / image_width as f32;
        let y = display.height() / image_height as f32;
        Rect::from_min_max(
            display.min + Vec2::new(self.left as f32 * x, self.top as f32 * y),
            display.min + Vec2::new(self.right as f32 * x, self.bottom as f32 * y),
        )
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ScreenSelection {
    pub(crate) start: Pos2,
    pub(crate) current: Pos2,
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISPLAY: Rect = Rect::from_min_max(Pos2::new(10.0, 20.0), Pos2::new(210.0, 120.0));

    #[test]
    fn reversed_drag_covers_expected_pixels() {
        let selection = PixelSelection::from_screen(
            Pos2::new(110.0, 70.0),
            Pos2::new(60.0, 45.0),
            DISPLAY,
            100,
            50,
        )
        .unwrap();
        assert_eq!(
            selection,
            PixelSelection {
                left: 25,
                top: 12,
                right: 50,
                bottom: 25,
            }
        );
        assert_eq!(selection.width(), 25);
        assert_eq!(selection.height(), 13);
    }

    #[test]
    fn drag_is_clamped_to_image_edges() {
        let selection = PixelSelection::from_screen(
            Pos2::new(-100.0, -100.0),
            Pos2::new(500.0, 500.0),
            DISPLAY,
            100,
            50,
        )
        .unwrap();
        assert_eq!(
            selection,
            PixelSelection {
                left: 0,
                top: 0,
                right: 100,
                bottom: 50,
            }
        );
    }

    #[test]
    fn tiny_fractional_drag_selects_one_pixel_but_click_selects_nothing() {
        assert_eq!(
            PixelSelection::from_screen(
                Pos2::new(20.0, 30.0),
                Pos2::new(20.1, 30.1),
                DISPLAY,
                100,
                50,
            ),
            Some(PixelSelection {
                left: 5,
                top: 5,
                right: 6,
                bottom: 6,
            })
        );
        assert_eq!(
            PixelSelection::from_screen(
                Pos2::new(20.0, 30.0),
                Pos2::new(20.0, 30.0),
                DISPLAY,
                100,
                50,
            ),
            None
        );
    }

    #[test]
    fn invalid_dimensions_and_non_finite_endpoints_are_rejected() {
        assert_eq!(
            PixelSelection::from_screen(Pos2::ZERO, Pos2::new(1.0, 1.0), Rect::NOTHING, 10, 10),
            None
        );
        assert_eq!(
            PixelSelection::from_screen(Pos2::ZERO, Pos2::new(f32::NAN, 1.0), DISPLAY, 10, 10),
            None
        );
        assert_eq!(
            PixelSelection::from_screen(Pos2::ZERO, Pos2::new(1.0, 1.0), DISPLAY, 0, 10),
            None
        );
    }

    #[test]
    fn pixel_selection_round_trips_to_display_coordinates() {
        let pixels = PixelSelection {
            left: 10,
            top: 5,
            right: 30,
            bottom: 25,
        };
        let screen = pixels.to_screen(DISPLAY, 100, 50);
        assert_eq!(screen.min, Pos2::new(30.0, 30.0));
        assert_eq!(screen.max, Pos2::new(70.0, 70.0));
    }
}
