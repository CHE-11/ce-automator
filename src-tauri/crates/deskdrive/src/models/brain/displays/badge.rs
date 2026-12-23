//! Live video has no frame caption. A small number and position indicator
//! identify the screen without sending extra user turns or changing its size.
use image::{Rgb, RgbImage};

use super::Display;

const DIGITS: [[u8; 5]; 11] = [
    [7, 5, 5, 5, 7],
    [2, 6, 2, 2, 7],
    [7, 1, 7, 4, 7],
    [7, 1, 7, 1, 7],
    [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7],
    [7, 1, 2, 2, 2],
    [7, 5, 7, 5, 7],
    [7, 5, 7, 1, 7],
    [1, 1, 2, 4, 4], // slash
];

impl Display {
    pub fn mark(self, image: &mut RgbImage) {
        let label = format!("{}/{}", self.number, self.total);
        let unit = (image.width().min(image.height()) / 260).clamp(2, 8);
        let width = (label.len() as u32 * 4 + 12) * unit;
        let height = 7 * unit;
        if width > image.width() / 3 || height > image.height() / 8 {
            return;
        }
        // Prefer a uniform stretch of title bar or taskbar over text or icons.
        let (left, top) = [image.height() - height, 0]
            .into_iter()
            .flat_map(|y| {
                (0..=image.width() - width)
                    .step_by(width as usize)
                    .map(move |x| (x, y))
            })
            .min_by_key(|&(x, y)| {
                let base = image.get_pixel(x, y);
                (y..y + height)
                    .step_by(2)
                    .flat_map(|row| (x..x + width).step_by(2).map(move |col| (col, row)))
                    .map(|(col, row)| {
                        let pixel = image.get_pixel(col, row);
                        (0..3)
                            .map(|i| u32::from(pixel[i].abs_diff(base[i])))
                            .sum::<u32>()
                    })
                    .sum::<u32>()
            })
            .unwrap();
        let fill = |img: &mut RgbImage, x, y, w, h, color| {
            for row in top + y..top + y + h {
                for col in left + x..left + x + w {
                    img.put_pixel(col, row, Rgb(color));
                }
            }
        };
        fill(image, 0, 0, width, height, [15, 44, 100]);
        for (i, ch) in label.bytes().enumerate() {
            let glyph = if ch == b'/' {
                10
            } else {
                usize::from(ch - b'0')
            };
            for (row, bits) in DIGITS[glyph].into_iter().enumerate() {
                for col in 0..3 {
                    if bits & (4 >> col) != 0 {
                        fill(
                            image,
                            (1 + i as u32 * 4 + col) * unit,
                            (row as u32 + 1) * unit,
                            unit,
                            unit,
                            [255; 3],
                        );
                    }
                }
            }
        }
        // The cyan rectangle locates this monitor within the virtual desktop.
        let b = self.bounds;
        let d = self.desktop;
        let scale = (9.0 * unit as f64 / d.width as f64).min(5.0 * unit as f64 / d.height as f64);
        let px = |n: u32| (n as f64 * scale) as u32;
        let x = width - 10 * unit;
        fill(image, x, unit, px(d.width), px(d.height), [75, 100, 147]);
        fill(
            image,
            x + px(b.x.abs_diff(d.x)),
            unit + px(b.y.abs_diff(d.y)),
            px(b.width).max(1),
            px(b.height).max(1),
            [108, 236, 255],
        );
    }
}
