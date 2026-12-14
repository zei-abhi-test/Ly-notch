use crate::ui::geometry::PillRect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShelfAction {
    ClearAll,
    RemoveIndex(usize),
}

pub fn clear_button_rect(pill: PillRect) -> (f32, f32, f32, f32) {
    (pill.x + pill.width - 68.0, pill.y + 14.0, 52.0, 22.0)
}

pub fn shelf_chip_rects(pill: PillRect, count: usize) -> Vec<(f32, f32, f32, f32)> {
    let mut out = Vec::new();
    let max_chips = count.min(3);
    let chip_w = 98.0;
    let chip_h = 26.0;
    let y = pill.y + pill.height - 38.0;
    for i in 0..max_chips {
        out.push((pill.x + 16.0 + (i as f32) * (chip_w + 8.0), y, chip_w, chip_h));
    }
    out
}

pub fn shelf_drag_area(pill: PillRect) -> (f32, f32, f32, f32) {
    (pill.x + 14.0, pill.y + 40.0, pill.width - 28.0, pill.height - 50.0)
}

pub fn hit_test_shelf(x: f32, y: f32, pill: PillRect, count: usize) -> Option<ShelfAction> {
    if count > 0 && in_rect(x, y, clear_button_rect(pill)) {
        return Some(ShelfAction::ClearAll);
    }
    for (idx, rect) in shelf_chip_rects(pill, count).into_iter().enumerate() {
        if in_rect(x, y, rect) {
            return Some(ShelfAction::RemoveIndex(idx));
        }
    }
    None
}

pub fn in_shelf_drag_area(x: f32, y: f32, pill: PillRect) -> bool {
    in_rect(x, y, shelf_drag_area(pill))
}

fn in_rect(x: f32, y: f32, rect: (f32, f32, f32, f32)) -> bool {
    x >= rect.0 && x <= rect.0 + rect.2 && y >= rect.1 && y <= rect.1 + rect.3
}
