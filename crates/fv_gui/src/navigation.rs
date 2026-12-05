use std::path::{Path, PathBuf};

/// Ordered image-list state, independent of filesystem and GUI code.
#[derive(Debug, Default)]
pub(crate) struct Navigation {
    entries: Vec<PathBuf>,
    current: Option<usize>,
}

impl Navigation {
    pub(crate) fn set_files(&mut self, entries: Vec<PathBuf>) {
        self.entries = entries;
        self.current = if self.entries.is_empty() {
            None
        } else {
            Some(0)
        };
    }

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
        let mut nav = Navigation::new(Vec::new(), None);
        assert_eq!(nav.current_index(), None);
        assert_eq!(nav.previous(), None);
        assert_eq!(nav.next(), None);
    }

    #[test]
    fn explicit_selection_and_single_item_wrap_are_stable() {
        let paths = paths(&["a", "b"]);
        let mut nav = Navigation::new(paths.clone(), Some(&paths[1]));
        assert_eq!(nav.current_index(), Some(1));
        assert_eq!(nav.previous(), Some(paths[0].as_path()));
        assert_eq!(nav.next(), Some(paths[1].as_path()));
    }

    #[test]
    fn movement_wraps_in_both_directions() {
        let paths = paths(&["a", "b", "c"]);
        let mut nav = Navigation::new(paths.clone(), Some(&paths[0]));
        // From "a" (index 0), previous wraps to "c" (index 2)
        assert_eq!(nav.previous(), Some(paths[2].as_path()));
        // From "c" (index 2), next wraps to "a" (index 0)
        assert_eq!(nav.next(), Some(paths[0].as_path()));
        // Another next goes to "b" (index 1)
        assert_eq!(nav.next(), Some(paths[1].as_path()));
        // Previous from "b" goes back to "a"
        assert_eq!(nav.previous(), Some(paths[0].as_path()));
    }

    #[test]
    fn missing_selected_path_falls_back_to_first_entry() {
        let paths = paths(&["a", "b"]);
        let nav = Navigation::new(paths.clone(), Some(Path::new("missing")));
        assert_eq!(nav.current_index(), Some(0));
    }

    #[test]
    fn single_item_wraps_to_itself() {
        let paths = paths(&["a"]);
        let mut nav = Navigation::new(paths.clone(), Some(&paths[0]));
        assert_eq!(nav.previous(), Some(paths[0].as_path()));
        assert_eq!(nav.next(), Some(paths[0].as_path()));
    }
}
