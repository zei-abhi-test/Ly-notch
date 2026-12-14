use crate::core::state::UiSnapshot;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PillRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
}

pub fn pill_rect_from_snapshot(
    snapshot: &UiSnapshot,
    canvas_width: f32,
    top_padding: f32,
) -> PillRect {
    let x = (canvas_width - snapshot.width) * 0.5 + snapshot.offset_x;
    PillRect {
        x,
        y: top_padding,
        width: snapshot.width,
        height: snapshot.height,
        radius: snapshot.corner_radius,
    }
}

/// Signed distance from point `(px, py)` to the rounded rectangle `rect`.
///
/// - Returns `< 0.0` strictly inside the rounded pill
/// - Returns `0.0` on the boundary
/// - Returns `> 0.0` outside (including the rounded corner cutouts!)
///
/// Clamp `radius` to `[0.0, 0.5 * min(width, height)]`.
pub fn rounded_rect_sdf(px: f32, py: f32, rect: PillRect) -> f32 {
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return f32::INFINITY;
    }
    let half_w = rect.width * 0.5;
    let half_h = rect.height * 0.5;
    let r = rect.radius.clamp(0.0, half_w.min(half_h));

    let cx = rect.x + half_w;
    let cy = rect.y + half_h;
    let dx = (px - cx).abs() - (half_w - r);
    let dy = (py - cy).abs() - (half_h - r);

    let outside = dx.max(0.0).hypot(dy.max(0.0));
    let inside = dx.max(dy).min(0.0);
    outside + inside - r
}

/// Returns `true` when `(px, py)` falls on or inside the rounded pill (`sdf <= 0.0`).
pub fn hit_test_pill(px: f32, py: f32, rect: PillRect) -> bool {
    rounded_rect_sdf(px, py, rect) <= 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_pill() -> PillRect {
        PillRect {
            x: 100.0,
            y: 8.0,
            width: 148.0,
            height: 32.0,
            radius: 16.0,
        }
    }

    #[test]
    fn center_and_interior_are_inside() {
        let pill = sample_pill();
        assert!(hit_test_pill(174.0, 24.0, pill));
        assert!(rounded_rect_sdf(174.0, 24.0, pill) < 0.0);
    }

    #[test]
    fn straight_edge_boundary_matches_zero() {
        let pill = sample_pill();
        let sdf = rounded_rect_sdf(174.0, 8.0, pill);
        assert!(sdf.abs() < 1e-4, "expected 0.0 on top edge, got {sdf}");
        assert!(hit_test_pill(174.0, 8.0, pill));
    }

    #[test]
    fn corner_cutout_outside_arc_passes_clicks_through() {
        let pill = sample_pill();
        // Top-left bounding-box corner (101, 9) lies inside the AABB
        // but outside the r=16 rounded arc centered at (116, 24).
        assert!(!hit_test_pill(101.0, 9.0, pill));
        assert!(rounded_rect_sdf(101.0, 9.0, pill) > 2.0);
    }

    #[test]
    fn two_pixels_outside_curved_cap_is_outside() {
        let pill = sample_pill();
        // Leftmost edge is x = 100.0 at vertical center y = 24.0; 2px left is x = 98.0.
        let sdf = rounded_rect_sdf(98.0, 24.0, pill);
        assert!((sdf - 2.0).abs() < 1e-4, "expected ~2.0, got {sdf}");
        assert!(!hit_test_pill(98.0, 24.0, pill));
    }

    #[test]
    fn oversized_radius_is_clamped_safely() {
        let pill = PillRect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 40.0,
            radius: 999.0,
        };
        assert!(hit_test_pill(50.0, 20.0, pill));
        assert!(!hit_test_pill(1.0, 1.0, pill));
    }
}
