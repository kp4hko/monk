//! Headless, straight-alpha RGBA rendering for three compact tray count chips.

const HEIGHT: u32 = 18;
const GAP: u32 = 3;
const MIN_WIDTH: u32 = 18;
const TEXT_HEIGHT: f64 = 10.0;
const CELL: f64 = TEXT_HEIGHT / 7.0;
const RADIUS: f64 = 5.0;
const SAMPLES: u32 = 4;
const COLORS: [[u8; 3]; 3] = [[255, 204, 0], [52, 199, 89], [142, 142, 147]];
const INK: [u8; 3] = [24, 24, 26];

// Five columns per row, most significant bit on the left.
const DIGITS: [[u8; 7]; 10] = [
    [
        0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
    ],
    [
        0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
    ],
    [
        0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
    ],
    [
        0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
    ],
    [
        0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
    ],
    [
        0b11111, 0b10000, 0b10000, 0b11110, 0b00001, 0b00001, 0b11110,
    ],
    [
        0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
    ],
    [
        0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
    ],
    [
        0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
    ],
    [
        0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
    ],
];

/// A tightly packed, row-major RGBA8 bitmap with straight (not premultiplied) alpha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

fn text_width(digits: &str) -> f64 {
    (digits.len() * 6 - 1) as f64 * CELL
}

fn chip_width(digits: &str) -> u32 {
    MIN_WIDTH.max((text_width(digits) + 8.0).ceil() as u32)
}

fn inside_chip(x: f64, y: f64, width: f64) -> bool {
    let dx = x - x.clamp(RADIUS, width - RADIUS);
    let dy = y - y.clamp(RADIUS, f64::from(HEIGHT) - RADIUS);
    dx * dx + dy * dy <= RADIUS * RADIUS
}

fn inside_text(x: f64, y: f64, width: f64, digits: &str) -> bool {
    let x = x - (width - text_width(digits)) / 2.0;
    let y = y - (f64::from(HEIGHT) - TEXT_HEIGHT) / 2.0;
    if x < 0.0 || x >= text_width(digits) || !(0.0..TEXT_HEIGHT).contains(&y) {
        return false;
    }
    let column = (x / CELL).floor() as usize;
    let digit = usize::from(digits.as_bytes()[column / 6] - b'0');
    let row = (y / CELL).floor() as usize;
    column % 6 < 5 && DIGITS[digit][row] & (1 << (4 - column % 6)) != 0
}

/// Render yellow, green, and grey count chips at 18 logical points high.
///
/// Counts are displayed in full decimal notation, including zero. Chips have a
/// minimum width of 18 points, grow to fit their text, and have 3-point gaps.
/// Geometry is identical at both scales; only the pixel density changes.
///
/// # Panics
/// Panics unless `scale` is 1 or 2.
pub fn render(counts: [usize; 3], scale: u32) -> Bitmap {
    assert!(matches!(scale, 1 | 2), "tray chip scale must be 1 or 2");
    let digits = counts.map(|count| count.to_string());
    let widths = digits.each_ref().map(|text| chip_width(text));
    let width = (widths.iter().sum::<u32>() + GAP * 2) * scale;
    let height = HEIGHT * scale;
    let mut bitmap = Bitmap {
        width,
        height,
        pixels: vec![0; width as usize * height as usize * 4],
    };
    let mut left = 0;
    for chip in 0..3 {
        let logical_width = f64::from(widths[chip]);
        for py in 0..height {
            for px in 0..widths[chip] * scale {
                let mut covered = 0;
                let mut rgb = [0u32; 3];
                for sy in 0..SAMPLES {
                    for sx in 0..SAMPLES {
                        let x = (f64::from(px) + (f64::from(sx) + 0.5) / f64::from(SAMPLES))
                            / f64::from(scale);
                        let y = (f64::from(py) + (f64::from(sy) + 0.5) / f64::from(SAMPLES))
                            / f64::from(scale);
                        if inside_chip(x, y, logical_width) {
                            covered += 1;
                            let color = if inside_text(x, y, logical_width, &digits[chip]) {
                                INK
                            } else {
                                COLORS[chip]
                            };
                            for channel in 0..3 {
                                rgb[channel] += u32::from(color[channel]);
                            }
                        }
                    }
                }
                if covered != 0 {
                    let offset = (py as usize * width as usize + (left + px) as usize) * 4;
                    for (channel, sum) in rgb.into_iter().enumerate() {
                        bitmap.pixels[offset + channel] =
                            (sum + covered / 2).checked_div(covered).unwrap_or(0) as u8;
                    }
                    bitmap.pixels[offset + 3] =
                        ((covered * 255 + SAMPLES * SAMPLES / 2) / (SAMPLES * SAMPLES)) as u8;
                }
            }
        }
        left += (widths[chip] + GAP) * scale;
    }
    bitmap
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(bitmap: &Bitmap, x: u32, y: u32) -> &[u8] {
        let offset = (y as usize * bitmap.width as usize + x as usize) * 4;
        &bitmap.pixels[offset..offset + 4]
    }

    #[test]
    fn zeros_are_compact() {
        let bitmap = render([0; 3], 1);
        assert_eq!((bitmap.width, bitmap.height), (60, 18));
        assert_eq!(bitmap.pixels.len(), 60 * 18 * 4);
    }

    #[test]
    fn multiple_digits_expand_and_maximum_is_bounded() {
        assert!(render([10, 0, 0], 1).width > render([0; 3], 1).width);
        assert!(render([100, 0, 0], 1).width > render([10, 0, 0], 1).width);
        let maximum = usize::MAX.to_string();
        let width = chip_width(&maximum);
        assert!(f64::from(width) >= text_width(&maximum) + 8.0);
        let bitmap = render([usize::MAX; 3], 2);
        assert_eq!(bitmap.width, (width * 3 + 6) * 2);
        assert!(bitmap.width < 1200);
        assert!(bitmap.pixels.len() < 200_000);
    }

    #[test]
    fn corners_and_gaps_are_transparent_and_edges_are_smooth() {
        for scale in [1, 2] {
            let bitmap = render([0; 3], scale);
            for left in [0, 21, 42] {
                for x in [left * scale, (left + 18) * scale - 1] {
                    for y in [0, bitmap.height - 1] {
                        assert_eq!(pixel(&bitmap, x, y), &[0, 0, 0, 0]);
                    }
                }
            }
            for x in (18 * scale..21 * scale).chain(39 * scale..42 * scale) {
                for y in 0..bitmap.height {
                    assert_eq!(pixel(&bitmap, x, y), &[0, 0, 0, 0]);
                }
            }
            assert!(
                bitmap
                    .pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[3] > 0 && p[3] < 255)
            );
        }
    }

    #[test]
    fn each_chip_has_its_color_and_dark_text() {
        for scale in [1, 2] {
            let bitmap = render([0, 8, 9], scale);
            for (chip, color) in COLORS.iter().enumerate() {
                let left = chip as u32 * 21 * scale;
                let pixels: Vec<_> = (0..bitmap.height)
                    .flat_map(|y| (left..left + 18 * scale).map(move |x| (x, y)))
                    .map(|(x, y)| pixel(&bitmap, x, y))
                    .collect();
                assert!(pixels.iter().any(|p| p[..3] == color[..] && p[3] == 255));
                assert!(pixels.iter().any(|p| p[..3] == INK && p[3] == 255));
            }
        }
    }

    #[test]
    fn dimensions_scale_consistently() {
        for counts in [[0; 3], [1, 42, 999], [usize::MAX; 3]] {
            let one = render(counts, 1);
            let two = render(counts, 2);
            assert_eq!((two.width, two.height), (one.width * 2, one.height * 2));
            assert_eq!(two.pixels.len(), one.pixels.len() * 4);
        }
    }

    #[test]
    fn digits_are_distinct_and_all_positions_are_rendered() {
        let variants: Vec<_> = (0..10).map(|n| render([n, 0, 0], 1)).collect();
        for a in 0..10 {
            for b in a + 1..10 {
                assert_ne!(variants[a].pixels, variants[b].pixels);
            }
        }
        let baseline = render([11111, 0, 0], 1);
        for count in [21111, 12111, 11211, 11121, 11112] {
            let changed = render([count, 0, 0], 1);
            assert_eq!(baseline.width, changed.width);
            assert_ne!(baseline.pixels, changed.pixels);
        }
    }

    #[test]
    #[should_panic(expected = "tray chip scale must be 1 or 2")]
    fn rejects_zero_scale() {
        render([0; 3], 0);
    }

    #[test]
    #[should_panic(expected = "tray chip scale must be 1 or 2")]
    fn rejects_large_scale() {
        render([0; 3], 3);
    }
}
