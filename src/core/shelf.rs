use std::path::PathBuf;

pub const MAX_SHELF_ITEMS: usize = 16;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileShelf {
    pub items: Vec<PathBuf>,
    pub drag_hovering: bool,
}

impl FileShelf {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn add_paths(&mut self, paths: Vec<PathBuf>) -> usize {
        let mut added = 0;
        for path in paths {
            if self.items.len() >= MAX_SHELF_ITEMS {
                break;
            }
            if !self.items.contains(&path) {
                self.items.push(path);
                added += 1;
            }
        }
        added
    }

    pub fn remove_at(&mut self, index: usize) -> Option<PathBuf> {
        if index < self.items.len() {
            Some(self.items.remove(index))
        } else {
            None
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.drag_hovering = false;
    }

    pub fn item_labels(&self) -> Vec<String> {
        self.items
            .iter()
            .map(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| p.display().to_string())
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplicates_and_caps_shelf_items() {
        let mut shelf = FileShelf::default();
        let added = shelf.add_paths(vec![
            PathBuf::from(r"C:\a.txt"),
            PathBuf::from(r"C:\a.txt"),
            PathBuf::from(r"C:\dir\b.png"),
        ]);
        assert_eq!(added, 2);
        assert_eq!(shelf.item_labels(), vec!["a.txt", "b.png"]);

        shelf.remove_at(0);
        assert_eq!(shelf.len(), 1);
        shelf.clear();
        assert!(shelf.is_empty());
    }
}
