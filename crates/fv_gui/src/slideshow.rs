use std::time::{Duration, Instant};

/// Deadline-based slideshow state. Time is supplied by callers for deterministic tests.
#[derive(Debug)]
pub(crate) struct Slideshow {
    interval: Duration,
    deadline: Option<Instant>,
}

impl Default for Slideshow {
    fn default() -> Self {
        Self {
            interval: Duration::from_secs(3),
            deadline: None,
        }
    }
}

impl Slideshow {
    pub(crate) fn enabled(&self) -> bool {
        self.deadline.is_some()
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    pub(crate) fn set_interval(&mut self, interval: Duration) {
        self.interval = interval.max(Duration::from_millis(1));
    }

    pub(crate) fn toggle(&mut self, now: Instant) -> bool {
        if self.enabled() {
            self.deadline = None;
        } else {
            self.deadline = Some(now + self.interval);
        }
        self.enabled()
    }

    pub(crate) fn reset(&mut self, now: Instant) {
        if self.enabled() {
            self.deadline = Some(now + self.interval);
        }
    }

    /// Emits at most one advance per call and schedules from the observed time,
    /// so a delayed GUI frame cannot cause a burst of catch-up advances.
    pub(crate) fn poll(&mut self, now: Instant) -> bool {
        let Some(deadline) = self.deadline else {
            return false;
        };
        if now < deadline {
            return false;
        }
        self.deadline = Some(now + self.interval);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_interval_changes_the_next_deadline() {
        let start = Instant::now();
        let mut slideshow = Slideshow::default();
        slideshow.set_interval(Duration::from_millis(25));
        slideshow.toggle(start);
        assert_eq!(
            slideshow.deadline(),
            Some(start + Duration::from_millis(25))
        );
        assert!(slideshow.poll(start + Duration::from_millis(25)));
    }

    #[test]
    fn disabled_slideshow_never_advances() {
        let start = Instant::now();
        let mut slideshow = Slideshow::default();
        assert!(!slideshow.enabled());
        assert!(!slideshow.poll(start + Duration::from_secs(100)));
    }

    #[test]
    fn deadline_is_exact_and_late_frames_do_not_burst() {
        let start = Instant::now();
        let mut slideshow = Slideshow::default();
        assert!(slideshow.toggle(start));
        assert!(!slideshow.poll(start + Duration::from_millis(2_999)));
        assert!(slideshow.poll(start + Duration::from_secs(3)));
        assert_eq!(slideshow.deadline(), Some(start + Duration::from_secs(6)));

        assert!(slideshow.poll(start + Duration::from_secs(30)));
        assert_eq!(slideshow.deadline(), Some(start + Duration::from_secs(33)));
        assert!(!slideshow.poll(start + Duration::from_secs(30)));
    }

    #[test]
    fn manual_reset_postpones_only_an_enabled_slideshow() {
        let start = Instant::now();
        let mut slideshow = Slideshow::default();
        slideshow.reset(start);
        assert_eq!(slideshow.deadline(), None);

        slideshow.toggle(start);
        slideshow.reset(start + Duration::from_secs(1));
        assert!(!slideshow.poll(start + Duration::from_secs(3)));
        assert!(slideshow.poll(start + Duration::from_secs(4)));
    }

    #[test]
    fn toggling_off_clears_pending_advance() {
        let start = Instant::now();
        let mut slideshow = Slideshow::default();
        slideshow.toggle(start);
        assert!(!slideshow.toggle(start + Duration::from_secs(1)));
        assert_eq!(slideshow.deadline(), None);
        assert!(!slideshow.poll(start + Duration::from_secs(10)));
    }
}
