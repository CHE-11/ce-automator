//! Both native windows and the in-memory preview use premultiplied RGBA.

use cosmic_text::{
    Align, Attrs, Buffer, Color, Ellipsize, EllipsizeHeightLimit, FontSystem, Metrics, Shaping,
    SwashCache, Weight, Wrap,
};
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

use super::*;
use crate::ui_copy::*;

const INK: Color = Color::rgb(244, 241, 234);
const MUTED: Color = Color::rgb(156, 160, 168);
const ACCENT: Color = Color::rgb(217, 78, 40);
const GLASS_GLOW: Color = Color::rgb(125, 211, 252);
const GLASS_LINE: Color = Color::rgb(240, 249, 255);
const SOFT_SHADOW: Color = Color::rgb(15, 23, 42);
const DARK: Color = Color::rgba(20, 21, 24, 248);
const RIM: Color = Color::rgba(47, 50, 56, 220);
const WHITE: Color = Color::rgb(255, 255, 255);

pub struct RenderedScene {
    pub canvas: Pixmap,
    pub pill: Pixmap,
    pub layout: PillLayout,
}

pub(super) struct Renderer {
    fonts: FontSystem,
    cache: SwashCache,
}

fn paint(color: Color) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.r(), color.g(), color.b(), color.a());
    paint
}

fn stroke(pixels: &mut Pixmap, path: &Path, color: Color, width: f32) {
    let stroke = Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    };
    pixels.stroke_path(path, &paint(color), &stroke, Transform::identity(), None);
}

fn outline(canvas: &mut Pixmap, path: &Path) {
    stroke(canvas, path, alpha(SOFT_SHADOW, 0.28), 3.4);
    stroke(canvas, path, alpha(GLASS_GLOW, 0.45), 2.4);
    stroke(canvas, path, alpha(GLASS_LINE, 0.92), 1.5);
}

fn fill(pixels: &mut Pixmap, path: &Path, color: Color) {
    pixels.fill_path(
        path,
        &paint(color),
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

fn rounded(b: Rect, radius: f32) -> Option<Path> {
    let (x, y, w, h) = (b.x as f32, b.y as f32, b.width as f32, b.height as f32);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = radius.min(w.min(h) * 0.5);
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(x + w - r, y);
    p.quad_to(x + w, y, x + w, y + r);
    p.line_to(x + w, y + h - r);
    p.quad_to(x + w, y + h, x + w - r, y + h);
    p.line_to(x + r, y + h);
    p.quad_to(x, y + h, x, y + h - r);
    p.line_to(x, y + r);
    p.quad_to(x, y, x + r, y);
    p.close();
    p.finish()
}

fn inset(b: Rect, dx: u32, dy: u32) -> Rect {
    Rect {
        x: b.x.saturating_add_unsigned(dx),
        y: b.y.saturating_add_unsigned(dy),
        width: b.width.saturating_sub(2 * dx),
        height: b.height.saturating_sub(2 * dy),
    }
}

fn raster(bounds: Rect) -> Result<Pixmap, OverlayError> {
    Pixmap::new(bounds.width, bounds.height)
        .ok_or_else(|| OverlayError::Backend(format!("pixmap {bounds:?}")))
}

fn arrow(a: (f32, f32), b: (f32, f32)) -> Option<Path> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx.hypot(dy);
    if len < 1.0 {
        return PathBuilder::from_circle(a.0, a.1, 2.0);
    }
    let (ux, uy) = (dx / len, dy / len);
    let head = (0.42 * len).min(18.0);
    let mut p = PathBuilder::new();
    p.move_to(a.0, a.1);
    p.line_to(b.0, b.1);
    for side in [-0.55, 0.55] {
        p.move_to(b.0, b.1);
        p.line_to(b.0 - head * (ux + side * uy), b.1 - head * (uy - side * ux));
    }
    p.finish()
}

impl Renderer {
    pub(super) fn new() -> Self {
        Self {
            fonts: FontSystem::new(),
            cache: SwashCache::new(),
        }
    }

    #[cfg(target_os = "windows")]
    pub(super) fn screen_number(&mut self, number: usize, size: u32) -> Option<Pixmap> {
        let mut pixels = Pixmap::new(size, size)?;
        let bounds = Rect { x: 0, y: 0, width: size, height: size };
        fill(&mut pixels, &rounded(bounds, size as f32 * 0.18)?, Color::rgb(130, 80, 231));
        self.text(&mut pixels, bounds, &number.to_string(), WHITE,
            (size as f32 * 0.6, Weight::BOLD, Align::Center), false);
        Some(pixels)
    }

    /// Source-over compositing into the premultiplied tiny-skia byte buffer.
    fn text(
        &mut self,
        pixels: &mut Pixmap,
        b: Rect,
        text: &str,
        color: Color,
        style: (f32, Weight, Align),
        editing: bool,
    ) -> i32 {
        if b.width == 0 || b.height == 0 || text.is_empty() {
            return 0;
        }
        let (size, weight, align) = style;
        let mut buffer = Buffer::new_empty(Metrics::new(size, b.height as f32));
        buffer.set_size(Some(b.width as f32), Some(b.height as f32));
        buffer.set_wrap(Wrap::None);
        let limit = EllipsizeHeightLimit::Lines(1);
        buffer.set_ellipsize(if editing {
            Ellipsize::Start(limit)
        } else {
            Ellipsize::End(limit)
        });
        buffer.set_text(
            text.lines().next().unwrap_or_default(),
            &Attrs::new().weight(weight),
            Shaping::Advanced,
            Some(align),
        );
        buffer.shape_until_scroll(&mut self.fonts, false);
        let width = buffer
            .layout_runs()
            .next()
            .map_or(0, |r| r.line_w.ceil() as i32);
        let (pw, ph) = (pixels.width() as i32, pixels.height() as i32);
        let dst = pixels.data_mut();
        buffer.draw(&mut self.fonts, &mut self.cache, color, |x, y, w, h, c| {
            for py in y..y + h as i32 {
                for px in x..x + w as i32 {
                    let (dx, dy) = (b.x + px, b.y + py);
                    if px < 0
                        || py < 0
                        || px >= b.width as i32
                        || py >= b.height as i32
                        || !(0..pw).contains(&dx)
                        || !(0..ph).contains(&dy)
                    {
                        continue;
                    }
                    let i = 4 * (dy as usize * pw as usize + dx as usize);
                    let alpha = u32::from(c.a());
                    for (d, s) in dst[i..i + 4].iter_mut().zip([c.r(), c.g(), c.b(), 255]) {
                        *d = ((u32::from(s) * alpha + u32::from(*d) * (255 - alpha) + 127) / 255)
                            as u8;
                    }
                }
            }
        });
        width
    }

    pub(super) fn render(
        &mut self,
        scene: &Scene,
        workspace: Rect,
        dock: Rect,
        command: &str,
        top_offset: u32,
    ) -> Result<RenderedScene, OverlayError> {
        let layout = PillLayout::with_top_offset(scene, dock, top_offset);
        let canvas = self.annotations(scene, workspace)?;
        let pill = self.pill(&scene.pill, &layout, command, None)?;
        Ok(RenderedScene {
            canvas,
            pill,
            layout,
        })
    }

    pub(super) fn annotations(
        &mut self,
        scene: &Scene,
        workspace: Rect,
    ) -> Result<Pixmap, OverlayError> {
        let mut canvas = raster(workspace)?;
        // Annotation sizes and coordinates are physical desktop pixels.
        let pos = |p: NormPoint| -> Result<_, OverlayError> {
            let (x, y) = p
                .to_pixel(scene.bounds)
                .map_err(|e| OverlayError::Backend(e.to_string()))?;
            Ok((
                (i64::from(x) - i64::from(workspace.x)) as f32 + 0.5,
                (i64::from(y) - i64::from(workspace.y)) as f32 + 0.5,
            ))
        };
        for shape in &scene.shapes {
            let path = match shape {
                OverlayShape::Circle { center, radius_px } => {
                    let (x, y) = pos(*center)?;
                    if !radius_px.is_finite() || *radius_px <= 0.0 {
                        return Err(OverlayError::Backend(format!("radius_px {radius_px}")));
                    }
                    PathBuilder::from_circle(x, y, *radius_px as f32)
                }
                OverlayShape::Box { bounds } => rounded(
                    Rect {
                        x: bounds.x.saturating_sub(workspace.x),
                        y: bounds.y.saturating_sub(workspace.y),
                        ..*bounds
                    },
                    6.0,
                ),
                OverlayShape::Arrow { from, to } => arrow(pos(*from)?, pos(*to)?),
                OverlayShape::Label { at, text } => {
                    let (x, y) = pos(*at)?;
                    let width =
                        (text.chars().count().min(40) as u32 * 10 + 24).min(workspace.width);
                    let b = Rect {
                        x: (x as i32).min((workspace.width - width) as i32),
                        y: (y as i32).min(workspace.height.saturating_sub(32) as i32),
                        width,
                        height: 32,
                    };
                    if let Some(bg) = rounded(b, 8.0) {
                        fill(&mut canvas, &bg, DARK);
                        outline(&mut canvas, &bg);
                        self.text(
                            &mut canvas,
                            inset(b, 8, 0),
                            text,
                            INK,
                            (14.0, Weight::SEMIBOLD, Align::Center),
                            false,
                        );
                    }
                    continue;
                }
            }
            .ok_or_else(|| OverlayError::Backend("annotation path".into()))?;
            outline(&mut canvas, &path);
        }
        Ok(canvas)
    }

    pub(super) fn pill(
        &mut self,
        state: &PillState,
        layout: &PillLayout,
        command: &str,
        phase: Option<HudPhase>,
    ) -> Result<Pixmap, OverlayError> {
        let s = layout.scale;
        let px = |n: f32| (s * n).round() as u32;
        let mut p = raster(layout.bounds)?;
        let b = Rect {
            x: 0,
            y: 0,
            ..layout.bounds
        };
        if let Some(bg) = rounded(inset(b, px(1.), px(1.)), 23.0 * s) {
            fill(&mut p, &bg, DARK);
            stroke(&mut p, &bg, RIM, 1.25 * s);
        }
        if let Some(r) = layout.hovered
            && let Some(bg) = rounded(r, 10. * s)
        {
            fill(&mut p, &bg, Color::rgb(56, 61, 70));
        }
        let orb = match state {
            PillState::Running => Color::rgb(34, 197, 94),
            PillState::Listening | PillState::Editing => ACCENT,
            PillState::Reviewing(_) | PillState::Paused => Color::rgb(229, 154, 43),
            PillState::Ready => Color::rgb(214, 211, 203),
            PillState::Offline => Color::rgb(255, 130, 110),
            PillState::Terminated => Color::rgb(113, 117, 126),
        };
        let (cx, cy) = (24.0 * s, layout.orb.y as f32 + 18.0 * s);
        if *state == PillState::Offline {
            let mut wifi = PathBuilder::new();
            for radius in [11., 7., 3.] {
                let r = radius * s;
                let y = cy + 8. * s - r;
                wifi.move_to(cx - r, y);
                wifi.quad_to(cx, y - r, cx + r, y);
            }
            stroke(&mut p, &wifi.finish().unwrap(), orb, 2. * s);
            let mut slash = PathBuilder::new();
            slash.move_to(cx - 10. * s, cy - 10. * s);
            slash.line_to(cx + 10. * s, cy + 10. * s);
            let slash = slash.finish().unwrap();
            stroke(&mut p, &slash, DARK, 5. * s);
            stroke(&mut p, &slash, orb, 2. * s);
        } else {
            for (radius, color) in [
                (11.0, Color::rgba(orb.r(), orb.g(), orb.b(), 45)),
                (6.0, orb),
            ] {
                fill(
                    &mut p,
                    &PathBuilder::from_circle(cx, cy, radius * s).unwrap(),
                    color,
                );
            }
        }
        self.status(&mut p, layout, state, phase, orb);
        self.editor(&mut p, layout, command, *state == PillState::Editing);
        self.buttons(&mut p, layout);
        Ok(p)
    }

    fn status(
        &mut self,
        p: &mut Pixmap,
        layout: &PillLayout,
        state: &PillState,
        phase: Option<HudPhase>,
        orb: Color,
    ) {
        let s = layout.scale;
        let px = |n: f32| (s * n).round() as u32;
        let status = layout.status;
        if let PillState::Reviewing(prompt) = state {
            let line = px(21.);
            let row = Rect {
                y: (status.height / 2).saturating_sub(line) as i32,
                height: line,
                ..status
            };
            let compact = layout.bounds.width <= 280 || row.width < px(280.);
            let timer = state.review_timer(Instant::now(), compact).unwrap();
            let title_width = px(134.).min(row.width.saturating_sub(px(42.)));
            self.text(
                p,
                Rect {
                    width: title_width,
                    ..row
                },
                state.status(),
                INK,
                (14.0 * s, Weight::BOLD, Align::Left),
                false,
            );
            self.text(
                p,
                Rect {
                    x: row.x + title_width as i32,
                    width: row.width.saturating_sub(title_width),
                    ..row
                },
                &timer,
                orb,
                (13.0 * s, Weight::MEDIUM, Align::Left),
                false,
            );
            self.text(
                p,
                Rect {
                    y: row.y + line as i32,
                    ..row
                },
                &prompt.summary,
                MUTED,
                (14.0 * s, Weight::NORMAL, Align::Left),
                false,
            );
        } else {
            self.text(
                p,
                status,
                phase.map_or_else(|| state.status(), HudPhase::label),
                INK,
                (14.0 * s, Weight::SEMIBOLD, Align::Left),
                false,
            );
        }
    }

    fn editor(&mut self, p: &mut Pixmap, layout: &PillLayout, command: &str, editing: bool) {
        let s = layout.scale;
        let px = |n: f32| (s * n).round() as u32;
        if let Some(input) = layout.editor
            && let Some(bg) = rounded(input, 12.0 * s)
        {
            fill(p, &bg, Color::rgb(30, 32, 37));
            if editing {
                stroke(p, &bg, ACCENT, 1.5 * s);
            }
            let (text, color) = if command.is_empty() && !editing && input.width < px(228.) {
                (STATUS_EDITING, MUTED)
            } else if command.is_empty() && !editing {
                (PLACEHOLDER_INPUT, MUTED)
            } else {
                (command, INK)
            };
            let area = inset(input, px(11.), 0);
            let width = self.text(
                p,
                area,
                text,
                color,
                (13.0 * s, Weight::NORMAL, Align::Left),
                editing,
            );
            if editing && area.width > 0 {
                let x = area.x + width.min(area.width as i32);
                if let Some(cursor) =
                    tiny_skia::Rect::from_xywh(x as f32, area.y as f32 + 8.0 * s, 1.5 * s, 20.0 * s)
                {
                    p.fill_rect(cursor, &paint(ACCENT), Transform::identity(), None);
                }
            }
        }
    }

    fn buttons(&mut self, p: &mut Pixmap, layout: &PillLayout) {
        let s = layout.scale;
        let background = |r, base: Color| {
            if layout.hovered == Some(r) {
                let lift = |v: u8| if v > 225 { v - 32 } else { v + 30 };
                Color::rgb(lift(base.r()), lift(base.g()), lift(base.b()))
            } else {
                base
            }
        };
        if let Some(r) = layout.display {
            let (x, y) = selector_icon_center(r, s);
            let screen = Rect {
                x: (x - 9. * s).round() as i32,
                y: (y - 8. * s).round() as i32,
                width: (18. * s).round() as u32,
                height: (13. * s).round() as u32,
            };
            if let Some(path) = rounded(screen, 2.5 * s) {
                stroke(p, &path, INK, 1.6 * s);
            }
            let mut lines = PathBuilder::new();
            lines.move_to(x, y + 5. * s);
            lines.line_to(x, y + 9. * s);
            lines.move_to(x - 5. * s, y + 9. * s);
            lines.line_to(x + 5. * s, y + 9. * s);
            selector_chevron(&mut lines, x, y, s);
            stroke(p, &lines.finish().unwrap(), INK, 1.6 * s);
        }
        if let Some(r) = layout.microphone {
            let (x, y) = selector_icon_center(r, s);
            let mut path = PathBuilder::new();
            path.move_to(x - 7. * s, y - 2. * s);
            path.cubic_to(
                x - 7. * s,
                y + 8. * s,
                x + 7. * s,
                y + 8. * s,
                x + 7. * s,
                y - 2. * s,
            );
            path.move_to(x, y + 5.5 * s);
            path.line_to(x, y + 10. * s);
            path.move_to(x - 3. * s, y + 10. * s);
            path.line_to(x + 3. * s, y + 10. * s);
            selector_chevron(&mut path, x, y, s);
            stroke(p, &path.finish().unwrap(), INK, 1.65 * s);
            meter(p, r, s, 0);
        }
        if let Some(r) = layout.settings {
            // Draw the gear directly so its appearance doesn't depend on emoji fonts.
            let x = r.x as f32 + r.width as f32 / 2.;
            let y = r.y as f32 + r.height as f32 / 2.;
            let mut path = PathBuilder::new();
            for i in 0..32 {
                let (sin, cos) = (i as f32 * std::f32::consts::TAU / 32.).sin_cos();
                let radius = if i % 4 < 2 { 10. } else { 7.5 } * s;
                let (a, b) = (x + radius * cos, y + radius * sin);
                if i == 0 {
                    path.move_to(a, b);
                } else {
                    path.line_to(a, b);
                }
            }
            path.close();
            stroke(p, &path.finish().unwrap(), INK, 1.5 * s);
            stroke(
                p,
                &PathBuilder::from_circle(x, y, 3. * s).unwrap(),
                INK,
                1.5 * s,
            );
        }
        if let Some(r) = layout.dock_button {
            let x = r.x as f32 + r.width as f32 / 2.;
            let y = r.y as f32 + r.height as f32 / 2.;
            // Keep the screen edge fixed and reverse the arrow for Undock.
            let direction = if layout.undock { 1. } else { -1. };
            let tip = y + (2. + direction * 6.) * s;
            let wing = tip - direction * 5. * s;
            let mut path = PathBuilder::new();
            path.move_to(x - 8. * s, y - 9. * s);
            path.line_to(x + 8. * s, y - 9. * s);
            path.move_to(x, y + (2. - direction * 6.) * s);
            path.line_to(x, tip);
            path.move_to(x - 5. * s, wing);
            path.line_to(x, tip);
            path.line_to(x + 5. * s, wing);
            stroke(p, &path.finish().unwrap(), INK, 2. * s);
        }
        if let Some(r) = layout.resume
            && let Some(bg) = rounded(r, 12. * s)
        {
            fill(p, &bg, background(r, Color::rgb(22, 145, 70)));
            let x = r.x as f32 + r.width as f32 / 2.;
            let y = r.y as f32 + r.height as f32 / 2.;
            let mut path = PathBuilder::new();
            path.move_to(x - 6. * s, y - 9. * s);
            path.line_to(x + 9. * s, y);
            path.line_to(x - 6. * s, y + 9. * s);
            path.close();
            fill(p, &path.finish().unwrap(), WHITE);
        }
        if let Some(r) = layout.stop
            && let Some(bg) = rounded(r, 12. * s)
        {
            if layout.pause {
                fill(p, &bg, background(r, ACCENT));
                let cx = r.x as f32 + r.width as f32 / 2.;
                let cy = r.y as f32 + r.height as f32 / 2.;
                let mut bars = PathBuilder::new();
                for x in [cx - 4. * s, cx + 4. * s] {
                    bars.move_to(x, cy - 6.5 * s);
                    bars.line_to(x, cy + 6.5 * s);
                }
                stroke(p, &bars.finish().unwrap(), WHITE, 4.5 * s);
            } else {
                fill(p, &bg, background(r, Color::rgb(200, 30, 30)));
                let side = (16. * s).round() as u32;
                let square = Rect {
                    x: r.x + (r.width.saturating_sub(side) / 2) as i32,
                    y: r.y + (r.height.saturating_sub(side) / 2) as i32,
                    width: side,
                    height: side,
                };
                if let Some(icon) = rounded(square, 2.5 * s) {
                    fill(p, &icon, WHITE);
                }
            }
        }
        for (rect, label, base, foreground) in [
            (layout.confirm, BTN_CONFIRM, INK, Color::rgb(20, 21, 24)),
            (layout.cancel, BTN_CANCEL, Color::rgb(39, 42, 48), INK),
        ] {
            let Some(rect) = rect else { continue };
            if let Some(bg) = rounded(rect, 12.0 * s) {
                fill(p, &bg, background(rect, base));
                self.text(
                    p,
                    rect,
                    label,
                    foreground,
                    (14.0 * s, Weight::BOLD, Align::Center),
                    false,
                );
            }
        }
    }
}

fn selector_icon_center(r: Rect, s: f32) -> (f32, f32) {
    (
        r.x as f32 + r.width as f32 * 0.5 - 5.5 * s,
        r.y as f32 + r.height as f32 * 0.5,
    )
}

fn selector_chevron(path: &mut PathBuilder, x: f32, y: f32, s: f32) {
    path.move_to(x + 14. * s, y - s);
    path.line_to(x + 17. * s, y + 2. * s);
    path.line_to(x + 20. * s, y - s);
}

pub(super) fn meter(p: &mut Pixmap, r: Rect, s: f32, level: u8) {
    let (x, y) = selector_icon_center(r, s);
    let capsule = Rect {
        x: (x - 4. * s).round() as i32,
        y: (y - 11. * s).round() as i32,
        width: (8. * s).round() as u32,
        height: (13. * s).round() as u32,
    };
    let Some(path) = rounded(capsule, 4. * s) else {
        return;
    };
    if level == 0 {
        stroke(p, &path, INK, 1.5 * s);
        return;
    }
    // Draw only the small level indicator on top of the cached pill.
    let height = (capsule.height * u32::from(level)).div_ceil(100);
    let bar = Rect {
        y: capsule.y + (capsule.height - height) as i32,
        height,
        ..capsule
    };
    let green = Color::rgb(56, 239, 136);
    if let Some(fill_path) = rounded(bar, 4. * s) {
        fill(p, &fill_path, green);
    }
    stroke(p, &path, green, 1.5 * s);
}

impl HudPhase {
    fn label(self) -> &'static str {
        match self {
            Self::Thinking => PHASE_THINKING,
            Self::Locating => PHASE_LOCATING,
            Self::Moving => PHASE_MOVING,
            Self::Clicking => PHASE_CLICKING,
            Self::Dragging => PHASE_DRAGGING,
            Self::Scrolling => PHASE_SCROLLING,
            Self::Typing => PHASE_TYPING,
            Self::Checking => PHASE_CHECKING,
        }
    }
}

pub(super) fn dock_bar(bounds: Rect, active: bool, elapsed: f32) -> Result<Pixmap, OverlayError> {
    let mut p = raster(bounds)?;
    let local = Rect {
        x: 0,
        y: 0,
        ..bounds
    };
    let height = bounds.height as f32;
    if let Some(edge) = rounded(local, height / 2.) {
        let tint = if active {
            let pulse = (elapsed * std::f32::consts::TAU / 1.6).cos();
            Color::rgba(255, 31, 49, (166. + 60. * pulse) as u8)
        } else {
            Color::rgba(114, 148, 175, 122)
        };
        fill(&mut p, &edge, tint);
        stroke(
            &mut p,
            &edge,
            Color::rgba(255, 255, 255, 185),
            height * 0.25,
        );
        let shine = inset(local, bounds.height, 0);
        let strip = Rect {
            height: (bounds.height / 3).max(1),
            ..shine
        };
        if let Some(path) = rounded(strip, height / 4.) {
            fill(&mut p, &path, Color::rgba(255, 255, 255, 62));
        }
    }
    Ok(p)
}

pub(super) fn breathe(base: &Pixmap, layout: &PillLayout, listening: bool, elapsed: f32) -> Pixmap {
    let mut p = base.clone();
    let s = layout.scale;
    let amplitude = 0.5 - 0.5 * (elapsed * std::f32::consts::TAU / 2.).cos();
    let color = if listening {
        ACCENT
    } else {
        Color::rgb(34, 197, 94)
    };
    if let Some(circle) = PathBuilder::from_circle(
        24. * s,
        layout.orb.y as f32 + 18. * s,
        (10. + 5. * amplitude) * s,
    ) {
        fill(&mut p, &circle, alpha(color, 0.08 + 0.17 * amplitude));
    }
    p
}

fn alpha(c: Color, opacity: f32) -> Color {
    Color::rgba(c.r(), c.g(), c.b(), (c.a() as f32 * opacity) as u8)
}

struct Marks<'a> {
    pixels: &'a mut Pixmap,
    damage: Vec<Rect>,
    scale: f32,
}

impl Marks<'_> {
    fn mark(&mut self, path: &Path, padding: f32) {
        let b = path.bounds();
        let pad = padding * self.scale + 1.;
        let x = (b.left() - pad).floor().max(0.) as i32;
        let y = (b.top() - pad).floor().max(0.) as i32;
        let right = ((b.right() + pad).ceil() as u32).min(self.pixels.width());
        let bottom = ((b.bottom() + pad).ceil() as u32).min(self.pixels.height());
        if right > x as u32 && bottom > y as u32 {
            self.damage.push(Rect {
                x,
                y,
                width: right - x as u32,
                height: bottom - y as u32,
            });
        }
    }

    fn ring(&mut self, (x, y): (f32, f32), radius: f32, opacity: f32, glow: bool) {
        let s = self.scale;
        if let Some(path) = PathBuilder::from_circle(x, y, radius * s) {
            self.mark(&path, 5.);
            if glow {
                stroke(
                    self.pixels,
                    &path,
                    alpha(GLASS_GLOW, opacity * 0.16),
                    7. * s,
                );
                stroke(
                    self.pixels,
                    &path,
                    alpha(SOFT_SHADOW, opacity * 0.18),
                    2.6 * s,
                );
                stroke(
                    self.pixels,
                    &path,
                    alpha(GLASS_LINE, opacity * 0.72),
                    1.35 * s,
                );
            } else {
                stroke(
                    self.pixels,
                    &path,
                    alpha(GLASS_GLOW, opacity * 0.26),
                    4.5 * s,
                );
                stroke(
                    self.pixels,
                    &path,
                    alpha(SOFT_SHADOW, opacity * 0.20),
                    2.4 * s,
                );
                stroke(
                    self.pixels,
                    &path,
                    alpha(GLASS_LINE, opacity * 0.90),
                    1.5 * s,
                );
            }
        }
    }

    fn target(&mut self, b: Option<Rect>, (x, y): (f32, f32), opacity: f32) {
        let s = self.scale;
        if let Some(rect) = b {
            if let Some(path) = rounded(rect, 8. * s) {
                self.mark(&path, 3.);
                fill(self.pixels, &path, alpha(GLASS_GLOW, opacity * 0.08));
                stroke(
                    self.pixels,
                    &path,
                    alpha(SOFT_SHADOW, opacity * 0.18),
                    2.6 * s,
                );
                stroke(
                    self.pixels,
                    &path,
                    alpha(GLASS_LINE, opacity * 0.85),
                    1.4 * s,
                );
            }
        } else if let Some(path) = PathBuilder::from_circle(x, y, 21.0 * s) {
            self.mark(&path, 4.);
            stroke(
                self.pixels,
                &path,
                alpha(GLASS_GLOW, opacity * 0.22),
                4. * s,
            );
            stroke(
                self.pixels,
                &path,
                alpha(SOFT_SHADOW, opacity * 0.18),
                2.4 * s,
            );
            stroke(
                self.pixels,
                &path,
                alpha(GLASS_LINE, opacity * 0.78),
                1.35 * s,
            );
        }
    }
}

impl Renderer {
    pub(super) fn cues(
        &mut self,
        pixels: &mut Pixmap,
        cues: &native::Cues,
        workspace: Rect,
        layout: &PillLayout,
    ) -> Vec<Rect> {
        let s = layout.scale;
        let point = |(x, y): (i32, i32)| {
            (
                x.saturating_sub(workspace.x) as f32 + 0.5,
                y.saturating_sub(workspace.y) as f32 + 0.5,
            )
        };
        let mut marks = Marks {
            pixels,
            damage: vec![],
            scale: s,
        };
        if let Some((target, opacity)) = cues.target {
            let b = target.bounds.map(|r| Rect {
                x: r.x.saturating_sub(workspace.x),
                y: r.y.saturating_sub(workspace.y),
                ..r
            });
            marks.target(b, point(target.point), opacity);
        }
        if let Some((from, to)) = cues.drag {
            let (x, y) = point(from);
            let (u, v) = point(to);
            let mut path = PathBuilder::new();
            path.move_to(x, y);
            path.line_to(u, v);
            if let Some(path) = path.finish() {
                marks.mark(&path, 2.);
                stroke(marks.pixels, &path, alpha(SOFT_SHADOW, 0.22), 2.4 * s);
                stroke(marks.pixels, &path, alpha(GLASS_GLOW, 0.85), 1.5 * s);
            }
            marks.ring((u, v), 8., 1., false);
        }
        if let Some((p, t)) = cues.ripple {
            marks.ring(point(p), 32. - 24. * (1. - t).powi(3), 1. - t, false);
        }
        if let Some(text) = &cues.shortcut {
            let mut badge = layout.badge(text);
            badge.x -= workspace.x;
            badge.y -= workspace.y;
            if let Some(path) = rounded(badge, 10. * s) {
                marks.mark(&path, 2.);
                fill(marks.pixels, &path, DARK);
                stroke(marks.pixels, &path, RIM, 1.5 * s);
                self.text(
                    marks.pixels,
                    badge,
                    text,
                    INK,
                    (14. * s, Weight::BOLD, Align::Center),
                    false,
                );
            }
        }
        marks.damage
    }
}

/// Keep the small patch under the cursor, including any stationary target,
/// vector or badge. Moving the pointer alone does not repaint those layers.
pub(super) fn halo(
    pixels: &mut Pixmap,
    (x, y): (i32, i32),
    workspace: Rect,
    scale: f32,
) -> Option<(Rect, Pixmap)> {
    use tiny_skia::IntRect;
    let x = x.checked_sub(workspace.x)?;
    let y = y.checked_sub(workspace.y)?;
    let radius = (19. * scale).ceil() as i32 + 1;
    let area = IntRect::from_ltrb(
        x.checked_sub(radius)?,
        y.checked_sub(radius)?,
        x.checked_add(radius + 1)?,
        y.checked_add(radius + 1)?,
    )?
    .intersect(&IntRect::from_xywh(0, 0, pixels.width(), pixels.height())?)?;
    let patch = pixels.clone_rect(area)?;
    let mut marks = Marks {
        pixels,
        damage: vec![],
        scale,
    };
    marks.ring((x as f32 + 0.5, y as f32 + 0.5), 12., 1., true);
    Some((
        Rect {
            x: area.x(),
            y: area.y(),
            width: area.width(),
            height: area.height(),
        },
        patch,
    ))
}
