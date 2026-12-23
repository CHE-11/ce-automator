//! A monitor image is a view of one observation. Keep its physical origin
//! for targeting, even when the user caps the transmitted image size.
mod badge;

use crate::desktop::{CoordinateMapper, Observation, Rect};
use image::{RgbImage, RgbaImage};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Display {
    pub number: usize,
    pub total: usize,
    pub bounds: Rect,
    pub desktop: Rect,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum View {
    #[default]
    Missing,
    Single,
    Monitor(usize),
    Window,
    Region,
    Numbered(usize),
    Unnumbered,
}

impl View {
    pub fn of(o: &Observation) -> Self {
        use crate::desktop::CaptureSource;
        let mut matching = o
            .monitors
            .iter()
            .enumerate()
            .filter(|(_, m)| m.bounds == o.bounds);
        match o.source {
            CaptureSource::Window => Self::Window,
            CaptureSource::Region => Self::Region,
            CaptureSource::Monitor => match (matching.next(), matching.next()) {
                (Some((index, _)), None) => Self::Monitor(index + 1),
                _ => Self::Region,
            },
            CaptureSource::Desktop if o.monitors.len() == 1 && matching.next().is_some() => {
                Self::Single
            }
            CaptureSource::Desktop if !Display::split(o).is_empty() => {
                Self::Numbered(o.monitors.len())
            }
            _ => Self::Unnumbered,
        }
    }

    pub fn numbered(self) -> bool {
        matches!(self, Self::Numbered(_))
    }

    pub fn guidance(self) -> String {
        match self {
            Self::Numbered(n) => format!(
                "Desktop with {n} numbered monitors. Use the blue badge number in monitor and coordinates local to that image. Wait for its image. Cyan shows its position. Never target the badge."
            ),
            Self::Missing => {
                "No image yet. Inspect before targeting. Only specify monitor for numbered images."
                    .into()
            }
            _ => format!(
                "Capture mode {self:?}. One unnumbered image. Omit monitor. Use normalized points relative to this image only."
            ),
        }
    }
}

impl Display {
    // An empty list means a single, unnumbered image. Never expand a window,
    // a selected region, or a restricted observation to other displays.
    pub fn split(o: &Observation) -> Vec<Self> {
        if o.monitors.len() < 2
            || o.source != crate::desktop::CaptureSource::Desktop
            || o.frame.dimensions() != (o.bounds.width, o.bounds.height)
            || CoordinateMapper::new(o.monitors.clone())
                .and_then(|m| m.bounds(None))
                .ok()
                != Some(o.bounds)
        {
            return Vec::new();
        }
        o.monitors
            .iter()
            .enumerate()
            .map(|(i, m)| Self {
                number: i + 1,
                total: o.monitors.len(),
                bounds: m.bounds,
                desktop: o.bounds,
            })
            .collect()
    }

    // Copy just this monitor's scanlines directly into the JPEG encoder's
    // RGB layout, without another full-resolution RGBA allocation.
    pub fn crop_rgb(self, frame: &RgbaImage) -> RgbImage {
        let b = self.bounds;
        let x = b.x.abs_diff(self.desktop.x) as usize;
        let y = b.y.abs_diff(self.desktop.y) as usize;
        let mut rgb = RgbImage::new(b.width, b.height);
        let rows = frame.chunks_exact(frame.width() as usize * 4).skip(y);
        for (src, dst) in rows.zip(rgb.chunks_exact_mut(b.width as usize * 3)) {
            let pixels = &src[x * 4..(x + b.width as usize) * 4];
            for (rgba, out) in pixels
                .as_chunks::<4>()
                .0
                .iter()
                .zip(dst.as_chunks_mut::<3>().0)
            {
                out.copy_from_slice(&rgba[..3]);
            }
        }
        rgb
    }

    pub fn first(o: &Observation) -> usize {
        let locate = |(x, y)| o.monitors.iter().position(|m| m.bounds.contains(x, y));
        o.active_window
            .as_ref()
            .and_then(|w| w.bounds)
            .and_then(|b| {
                locate((
                    b.x.saturating_add_unsigned(b.width / 2),
                    b.y.saturating_add_unsigned(b.height / 2),
                ))
            })
            .or_else(|| o.pointer?.point.to_pixel(o.bounds).ok().and_then(locate))
            .or_else(|| o.monitors.iter().position(|m| m.primary))
            .unwrap_or(0)
    }
}
