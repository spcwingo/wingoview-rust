use eframe::egui::Vec2;

const MIN_ZOOM: f32 = 0.05;
const MAX_ZOOM: f32 = 32.0;
const ZOOM_STEP: f32 = 1.25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ZoomMode {
    Fit,
    Manual,
}

#[derive(Debug)]
pub(crate) struct Zoom {
    mode: ZoomMode,
    factor: f32,
}

impl Default for Zoom {
    fn default() -> Self {
        Self {
            mode: ZoomMode::Fit,
            factor: 1.0,
        }
    }
}

impl Zoom {
    pub(crate) fn mode(&self) -> ZoomMode {
        self.mode
    }

    pub(crate) fn factor(&self) -> f32 {
        self.factor
    }

    pub(crate) fn fit(&mut self) {
        self.mode = ZoomMode::Fit;
    }

    pub(crate) fn original(&mut self) {
        self.mode = ZoomMode::Manual;
        self.factor = 1.0;
    }

    pub(crate) fn zoom_in(&mut self) {
        self.mode = ZoomMode::Manual;
        self.factor = (self.factor * ZOOM_STEP).clamp(MIN_ZOOM, MAX_ZOOM);
    }

    pub(crate) fn zoom_out(&mut self) {
        self.mode = ZoomMode::Manual;
        self.factor = (self.factor / ZOOM_STEP).clamp(MIN_ZOOM, MAX_ZOOM);
    }

    pub(crate) fn zoom_in_from(&mut self, displayed_scale: f32) {
        self.use_displayed_scale(displayed_scale);
        self.zoom_in();
    }

    pub(crate) fn zoom_out_from(&mut self, displayed_scale: f32) {
        self.use_displayed_scale(displayed_scale);
        self.zoom_out();
    }

    fn use_displayed_scale(&mut self, displayed_scale: f32) {
        if self.mode == ZoomMode::Fit && displayed_scale.is_finite() && displayed_scale > 0.0 {
            self.factor = displayed_scale;
        }
    }

    /// Returns the displayed size and scale for the current mode.
    pub(crate) fn layout(&self, image: Vec2, available: Vec2) -> (Vec2, f32) {
        if image.x <= 0.0 || image.y <= 0.0 || available.x <= 0.0 || available.y <= 0.0 {
            return (Vec2::ZERO, 0.0);
        }

        match self.mode() {
            ZoomMode::Fit => {
                let fitted = fit_size(image, available);
                (fitted, fitted.x / image.x)
            }
            ZoomMode::Manual => (image * self.factor, self.factor),
        }
    }
}

/// Scales arbitrary content into a bounding box without changing its aspect ratio.
pub(crate) fn fit_size(content: Vec2, bounds: Vec2) -> Vec2 {
    if content.x <= 0.0 || content.y <= 0.0 || bounds.x <= 0.0 || bounds.y <= 0.0 {
        return Vec2::ZERO;
    }
    content * (bounds.x / content.x).min(bounds.y / content.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_vec2_eq(actual: Vec2, expected: Vec2) {
        assert!((actual.x - expected.x).abs() < 1e-5, "x: {}", actual.x);
        assert!((actual.y - expected.y).abs() < 1e-5, "y: {}", actual.y);
    }

    #[test]
    fn fit_preserves_landscape_and_portrait_aspect_ratios() {
        let zoom = Zoom::default();
        let (landscape, landscape_scale) =
            zoom.layout(Vec2::new(800.0, 400.0), Vec2::new(400.0, 400.0));
        assert_vec2_eq(landscape, Vec2::new(400.0, 200.0));
        assert_eq!(landscape_scale, 0.5);

        let (portrait, portrait_scale) =
            zoom.layout(Vec2::new(400.0, 800.0), Vec2::new(400.0, 400.0));
        assert_vec2_eq(portrait, Vec2::new(200.0, 400.0));
        assert_eq!(portrait_scale, 0.5);
    }

    #[test]
    fn fit_can_enlarge_and_uses_the_tighter_constraint() {
        let zoom = Zoom::default();
        let (size, scale) = zoom.layout(Vec2::new(100.0, 50.0), Vec2::new(300.0, 100.0));
        assert_vec2_eq(size, Vec2::new(200.0, 100.0));
        assert_eq!(scale, 2.0);
    }

    #[test]
    fn manual_zoom_switches_mode_and_original_resets_scale() {
        let mut zoom = Zoom::default();
        zoom.zoom_in();
        assert_eq!(zoom.mode(), ZoomMode::Manual);
        let (size, _) = zoom.layout(Vec2::new(100.0, 80.0), Vec2::new(10.0, 10.0));
        assert_vec2_eq(size, Vec2::new(125.0, 100.0));
        zoom.original();
        assert_eq!(zoom.factor(), 1.0);
        let (size, _) = zoom.layout(Vec2::new(100.0, 80.0), Vec2::new(10.0, 10.0));
        assert_vec2_eq(size, Vec2::new(100.0, 80.0));
        zoom.fit();
        assert_eq!(zoom.mode(), ZoomMode::Fit);
    }

    #[test]
    fn zooming_from_fit_continues_at_the_visible_scale() {
        let mut zoom = Zoom::default();
        let (_, fitted_scale) = zoom.layout(Vec2::new(800.0, 400.0), Vec2::new(400.0, 400.0));
        zoom.zoom_in_from(fitted_scale);
        assert_eq!(zoom.mode(), ZoomMode::Manual);
        assert_eq!(zoom.factor(), 0.625);

        zoom.fit();
        zoom.zoom_out_from(fitted_scale);
        assert_eq!(zoom.factor(), 0.4);
    }

    #[test]
    fn repeated_zoom_is_clamped_to_finite_limits() {
        let mut zoom = Zoom::default();
        for _ in 0..200 {
            zoom.zoom_in();
        }
        assert_eq!(zoom.factor(), MAX_ZOOM);
        for _ in 0..400 {
            zoom.zoom_out();
        }
        assert_eq!(zoom.factor(), MIN_ZOOM);
        assert!(zoom.factor().is_finite());
    }

    #[test]
    fn degenerate_dimensions_do_not_produce_nan_or_infinity() {
        let zoom = Zoom::default();
        for (image, available) in [
            (Vec2::ZERO, Vec2::new(100.0, 100.0)),
            (Vec2::new(100.0, 100.0), Vec2::ZERO),
            (Vec2::new(-1.0, 100.0), Vec2::new(100.0, 100.0)),
        ] {
            let (size, scale) = zoom.layout(image, available);
            assert_eq!(size, Vec2::ZERO);
            assert_eq!(scale, 0.0);
        }
        assert_eq!(fit_size(Vec2::ZERO, Vec2::new(10.0, 10.0)), Vec2::ZERO);
    }
}
