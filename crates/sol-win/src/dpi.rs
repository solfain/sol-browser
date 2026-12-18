//! DPI-aware bounds math (per-monitor v2 awareness is applied at M2).

use sol_core::snapshots::Bounds;

/// Scales one pixel value between DPI contexts with rounding.
pub fn scale(value: i32, from_dpi: u32, to_dpi: u32) -> i32 {
    if from_dpi == 0 || to_dpi == 0 || from_dpi == to_dpi {
        return value;
    }
    let scaled = i64::from(value) * i64::from(to_dpi);
    let base = i64::from(from_dpi);
    // Round half away from zero.
    let rounded = if scaled >= 0 {
        (scaled + base / 2) / base
    } else {
        (scaled - base / 2) / base
    };
    rounded.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// Scales a bounds rectangle between DPI contexts (sizes round up on .5).
pub fn scale_bounds(bounds: Bounds, from_dpi: u32, to_dpi: u32) -> Bounds {
    Bounds {
        x: scale(bounds.x, from_dpi, to_dpi),
        y: scale(bounds.y, from_dpi, to_dpi),
        width: scale(bounds.width as i32, from_dpi, to_dpi).max(0) as u32,
        height: scale(bounds.height as i32, from_dpi, to_dpi).max(0) as u32,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn scales_with_rounding() {
        assert_eq!(scale(100, 96, 192), 200);
        assert_eq!(scale(100, 192, 96), 50);
        assert_eq!(scale(5, 96, 144), 8); // 7.5 rounds to 8
        assert_eq!(scale(-5, 96, 144), -8); // symmetric rounding
        assert_eq!(scale(42, 96, 96), 42);
        assert_eq!(scale(42, 0, 96), 42, "degenerate DPI passes through");
    }

    #[test]
    fn scales_bounds() {
        let b = Bounds { x: 10, y: -10, width: 800, height: 600 };
        let scaled = scale_bounds(b, 96, 192);
        assert_eq!(scaled, Bounds { x: 20, y: -20, width: 1600, height: 1200 });
    }
}
