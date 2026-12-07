//! Physical top-down desktop pixels in, physical rectangle out. Rune Rect
//! placement subsequently takes display-local logical points, not global pixels.
pub const PANEL_SIZE: (f32, f32) = (420.0, 620.0);
pub fn valid_scale(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}
pub fn place_panel(work: [f64; 4], tray: Option<[f64; 4]>, scale: f64) -> [f64; 4] {
    let [x, y, w, h] = work;
    let scale = valid_scale(scale);
    let pw = (PANEL_SIZE.0 as f64 * scale).min(w.max(0.0));
    let ph = (PANEL_SIZE.1 as f64 * scale).min(h.max(0.0));
    let (left, top) = tray
        .map(|[tx, ty, tw, th]| (tx + tw / 2.0 - pw / 2.0, ty + th + 6.0 * scale))
        .unwrap_or((x + (w - pw) / 2.0, y + 24.0 * scale));
    [
        left.clamp(x, x + (w - pw).max(0.0)),
        top.clamp(y, y + (h - ph).max(0.0)),
        pw,
        ph,
    ]
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clamps_negative_origins_retina_and_small_work_areas() {
        assert_eq!(
            place_panel(
                [-2400.0, -600.0, 2400.0, 1600.0],
                Some([-50.0, -650.0, 40.0, 50.0]),
                2.0
            ),
            [-840.0, -588.0, 840.0, 1240.0]
        );
        assert_eq!(
            place_panel([-500.0, 50.0, 320.0, 200.0], None, 2.0),
            [-500.0, 50.0, 320.0, 200.0]
        );
        assert_eq!(
            place_panel(
                [0.0, 24.0, 1440.0, 876.0],
                Some([700.0, 0.0, 20.0, 24.0]),
                1.0
            ),
            [500.0, 30.0, 420.0, 620.0]
        );
    }
    #[test]
    fn scaling_is_local_and_never_rescales_global_origins() {
        for scale in [1.0, 1.5, 2.0] {
            let rect = place_panel(
                [3000.0, -1000.0, 2000.0, 2000.0],
                Some([3500.0, -1040.0, 30.0, 40.0]),
                scale,
            );
            assert_eq!(rect[1], -1000.0 + 6.0 * scale);
            assert_eq!(rect[2], 420.0 * scale);
            assert_eq!(rect[0] + rect[2] / 2.0, 3515.0);
        }
        assert_eq!(valid_scale(f64::NAN), 1.0);
        assert_eq!(valid_scale(0.0), 1.0);
    }
}
