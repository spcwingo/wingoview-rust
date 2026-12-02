use std::path::{Path, PathBuf};

/// Ordered image-list state, independent of filesystem and GUI code.
#[derive(Debug, Default)]
pub(crate) struct Navigation {
    entries: Vec<PathBuf>,
    current: Option<usize>,
}

impl Navigation {
    pub(crate) fn new(entries: Vec<PathBuf>, selected: Option<&Path>) -> Self {
        let current = if entries.is_empty() {
            None
        } else {
            Some(
                selected
                    .and_then(|path| entries.iter().position(|entry| entry == path))
                    .unwrap_or(0),
            )
        };
        Self { entries, current }
    }

    pub(crate) fn entries(&self) -> &[PathBuf] {
        &self.entries
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn current_index(&self) -> Option<usize> {
        self.current
    }

    pub(crate) fn current_path(&self) -> Option<&Path> {
        self.current
            .and_then(|index| self.entries.get(index).map(PathBuf::as_path))
    }

    pub(crate) fn select(&mut self, index: usize) -> bool {
        if index >= self.entries.len() {
            return false;
        }
        self.current = Some(index);
        true
    }

    pub(crate) fn previous(&mut self) -> Option<&Path> {
        let current = self.current?;
        let index = if current == 0 {
            self.entries.len() - 1
        } else {
            current - 1
        };
        self.current = Some(index);
        self.current_path()
    }

    pub(crate) fn next(&mut self) -> Option<&Path> {
        let current = self.current?;
        self.current = Some((current + 1) % self.entries.len());
        self.current_path()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn empty_navigation_has_no_current_or_movement() {
        let mut navigation = Navigation::default();
        assert_eq!(navigation.current_path(), None);
        assert_eq!(navigation.previous(), None);
        assert_eq!(navigation.next(), None);
        assert!(!navigation.select(0));
    }

    #[test]
    fn movement_wraps_in_both_directions() {
        let mut navigation = Navigation::new(paths(&["a.png", "b.png", "c.png"]), None);
        assert_eq!(navigation.current_path(), Some(Path::new("a.png")));
        assert_eq!(navigation.previous(), Some(Path::new("c.png")));
        assert_eq!(navigation.next(), Some(Path::new("a.png")));
        assert_eq!(navigation.next(), Some(Path::new("b.png")));
    }

    #[test]
    fn explicit_selection_and_single_item_wrap_are_stable() {
        let mut navigation = Navigation::new(paths(&["a.png", "b.png"]), Some(Path::new("b.png")));
        assert_eq!(navigation.current_index(), Some(1));
        assert!(!navigation.select(2));
        assert_eq!(navigation.current_index(), Some(1));
        assert!(navigation.select(0));
        assert_eq!(navigation.current_path(), Some(Path::new("a.png")));

        let mut single = Navigation::new(paths(&["only.png"]), None);
        assert_eq!(single.next(), Some(Path::new("only.png")));
        assert_eq!(single.previous(), Some(Path::new("only.png")));
        assert_eq!(single.current_index(), Some(0));
    }

    #[test]
    fn missing_selected_path_falls_back_to_first_entry() {
        let navigation =
            Navigation::new(paths(&["a.png", "b.png"]), Some(Path::new("missing.png")));
        assert_eq!(navigation.current_index(), Some(0));
    }
}
