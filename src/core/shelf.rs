use std::path::PathBuf;

pub const MAX_SHELF_ITEMS: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShelfItemKind {
    File { path: PathBuf, size_bytes: u64 },
    Image { width: u32, height: u32, bmp_bytes: Vec<u8> },
    Link { url: String },
    Text { text: String },
}

impl ShelfItemKind {
    pub fn kind_tag(&self) -> &'static str {
        match self {
            Self::File { .. } => "FILE",
            Self::Image { .. } => "IMG",
            Self::Link { .. } => "LINK",
            Self::Text { .. } => "TEXT",
        }
    }

    pub fn same_content(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::File { path: a, .. }, Self::File { path: b, .. }) => a == b,
            (Self::Link { url: a }, Self::Link { url: b }) => a == b,
            (Self::Text { text: a }, Self::Text { text: b }) => a == b,
            (
                Self::Image {
                    width: w1,
                    height: h1,
                    bmp_bytes: b1,
                },
                Self::Image {
                    width: w2,
                    height: h2,
                    bmp_bytes: b2,
                },
            ) => w1 == w2 && h1 == h2 && b1 == b2,
            _ => false,
        }
    }

    pub fn title(&self) -> String {
        match self {
            Self::File { path, .. } => path
                .file_name()
                .and_then(|n| n.to_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| path.display().to_string()),
            Self::Image { width, height, .. } => format!("{width}x{height} Image"),
            Self::Link { url } => url
                .trim()
                .strip_prefix("https://")
                .or_else(|| url.trim().strip_prefix("http://"))
                .unwrap_or(url.trim())
                .trim_start_matches("www.")
                .to_string(),
            Self::Text { text } => {
                let single_line: String = text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                if single_line.chars().count() > 28 {
                    let prefix: String = single_line.chars().take(27).collect();
                    format!("{prefix}…")
                } else {
                    single_line
                }
            }
        }
    }

    pub fn subtitle(&self) -> String {
        match self {
            Self::File { path, size_bytes } => {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_uppercase())
                    .unwrap_or_default();
                let size_str = format_byte_size(*size_bytes);
                if ext.is_empty() {
                    size_str
                } else if *size_bytes > 0 {
                    format!("{ext} · {size_str}")
                } else {
                    ext
                }
            }
            Self::Image { width, height, .. } => format!("{width}×{height} PNG/BMP"),
            Self::Link { url } => url.clone(),
            Self::Text { text } => format!("{} chars", text.chars().count()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfItem {
    pub id: u64,
    pub kind: ShelfItemKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileShelf {
    pub items: Vec<ShelfItem>,
    pub drag_hovering: bool,
    pub auto_capture: bool,
    pub copied_flash_id: Option<u64>,
    next_id: u64,
}

impl Default for FileShelf {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            drag_hovering: false,
            auto_capture: true,
            copied_flash_id: None,
            next_id: 1,
        }
    }
}

impl FileShelf {
    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn file_paths(&self) -> Vec<PathBuf> {
        self.items
            .iter()
            .filter_map(|item| match &item.kind {
                ShelfItemKind::File { path, .. } => Some(path.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn add_paths(&mut self, paths: Vec<PathBuf>) -> usize {
        let mut added = 0;
        for path in paths {
            let size_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            if self.push_item(ShelfItemKind::File { path, size_bytes }) {
                added += 1;
            }
        }
        added
    }

    pub fn push_item(&mut self, kind: ShelfItemKind) -> bool {
        if self
            .items
            .first()
            .is_some_and(|head| head.kind.same_content(&kind))
        {
            return false;
        }
        if let Some(pos) = self.items.iter().position(|it| it.kind.same_content(&kind)) {
            let existing = self.items.remove(pos);
            self.items.insert(0, existing);
            return true;
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.items.insert(0, ShelfItem { id, kind });
        if self.items.len() > MAX_SHELF_ITEMS {
            self.items.truncate(MAX_SHELF_ITEMS);
        }
        true
    }

    pub fn remove_at(&mut self, index: usize) -> Option<ShelfItem> {
        if index < self.items.len() {
            let removed = self.items.remove(index);
            if self.copied_flash_id == Some(removed.id) {
                self.copied_flash_id = None;
            }
            Some(removed)
        } else {
            None
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.drag_hovering = false;
        self.copied_flash_id = None;
    }
}

pub fn format_byte_size(bytes: u64) -> String {
    if bytes == 0 {
        return String::new();
    }
    if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplicates_and_caps_shelf_items_at_twelve() {
        let mut shelf = FileShelf::default();
        let added = shelf.add_paths(vec![
            PathBuf::from(r"C:\a.txt"),
            PathBuf::from(r"C:\a.txt"),
            PathBuf::from(r"C:\dir\b.png"),
        ]);
        assert_eq!(added, 2);
        assert_eq!(shelf.items[0].kind.title(), "b.png");
        assert_eq!(shelf.items[1].kind.title(), "a.txt");

        assert!(shelf.push_item(ShelfItemKind::Link {
            url: "https://example.com".into()
        }));
        assert!(!shelf.push_item(ShelfItemKind::Link {
            url: "https://example.com".into()
        }));

        for i in 0..15 {
            shelf.push_item(ShelfItemKind::Text {
                text: format!("snippet {i}"),
            });
        }
        assert_eq!(shelf.len(), MAX_SHELF_ITEMS);
        assert_eq!(shelf.items[0].kind.kind_tag(), "TEXT");

        shelf.remove_at(0);
        assert_eq!(shelf.len(), MAX_SHELF_ITEMS - 1);
        shelf.clear();
        assert!(shelf.is_empty());
    }
}
