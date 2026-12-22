use super::*;
use crate::ui_copy::*;

// Keep AppKit's bottom-left point coordinates out of the pixel layout.
#[cfg(any(target_os = "macos", test))]
pub(super) mod appkit_geometry {
    pub fn top_inset(
        (y, height): (f64, f64),
        (visible_y, visible_height): (f64, f64),
        safe_top: f64,
        scale: f64,
    ) -> u32 {
        let menu = (y + height) - (visible_y + visible_height);
        (menu.max(safe_top).max(0.0) * scale.max(0.0)).ceil() as u32
    }

    pub fn flip_y(primary_height: f64, top: f64, height: f64) -> f64 {
        primary_height - top - height
    }

    pub fn local_pixel(x: f64, y: f64, height: f64, scale: f64) -> (i32, i32) {
        (
            (x * scale).floor() as i32,
            ((height - y) * scale).floor() as i32,
        )
    }
}

impl PillState {
    pub fn status(&self) -> &'static str {
        match self {
            Self::Ready => STATUS_READY,
            Self::Listening => STATUS_LISTENING,
            Self::Running => STATUS_RUNNING,
            Self::Paused => STATUS_PAUSED,
            Self::Offline => "Offline",
            Self::Editing => STATUS_EDITING,
            Self::Reviewing(_) => STATUS_REVIEWING,
            Self::Terminated => STATUS_TERMINATED,
        }
    }

    pub fn countdown(&self, now: Instant) -> Option<String> {
        self.review_timer(now, false)
    }

    pub(super) fn review_timer(&self, now: Instant, compact: bool) -> Option<String> {
        let Self::Reviewing(prompt) = self else {
            return None;
        };
        let remaining = prompt.deadline.saturating_duration_since(now);
        let seconds = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
        Some(if compact {
            format!("{seconds}s")
        } else {
            FMT_AUTO_CANCEL.replace("{}", &seconds.to_string())
        })
    }
}

/// The surface bounds are global. Hit regions are local to the Pill, in pixels.
/// Painting and interaction use the same layout, including on narrow displays.
#[derive(Debug, Clone)]
pub struct PillLayout {
    pub bounds: Rect,
    pub scale: f32,
    pub orb: Rect,
    pub editor: Option<Rect>,
    pub(super) settings: Option<Rect>,
    pub(super) microphone: Option<Rect>,
    pub(super) display: Option<Rect>,
    pub(super) hovered: Option<Rect>,
    pub(super) dock_button: Option<Rect>,
    pub(super) undock: bool,
    pub(super) bar: bool,
    /// Fixed rightmost control. Live sessions show Pause here while active.
    pub stop: Option<Rect>,
    pub(super) pause: bool,
    pub resume: Option<Rect>,
    pub confirm: Option<Rect>,
    pub cancel: Option<Rect>,
    pub(super) status: Rect,
    pub(super) host: Rect,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OrbAction {
    None,
    Edit,
    Resume,
}

/// Geometry and actions that determine the meaning of a queued click.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct InteractiveLayout {
    display: Option<Rect>,
    microphone: Option<Rect>,
    settings: Option<Rect>,
    dock_button: Option<Rect>,
    undock: bool,
    bounds: Rect,
    editor: Option<Rect>,
    resume: Option<Rect>,
    orb: Rect,
    orb_action: OrbAction,
    pub stop: Option<(Rect, Rect)>,
    pub pause: bool,
    pub confirm: Option<(Rect, Rect)>,
    cancel: Option<Rect>,
    pub review_id: Option<u64>,
}

/// Default distance from the top of the workspace to the Pill, in pixels.
pub const DEFAULT_TOP_OFFSET: u32 = 18;

const ICON_SIDE: i32 = 32;
const CONTROL_GAP: i32 = 4;
const ROW_HEIGHT: u32 = 48;
const STACKED_HEIGHT: u32 = 92;

impl PillLayout {
    pub fn new(scene: &Scene, workspace: Rect) -> Self {
        Self::with_top_offset(scene, workspace, DEFAULT_TOP_OFFSET)
    }

    /// Dock the Pill `top_offset` pixels below the top of its host display.
    /// `host` is the physical display hosting the Pill, not the combined
    /// virtual desktop: on asymmetric multi-monitor layouts the union has
    /// dead space where no display exists. The offset is clamped so the
    /// Pill stays fully inside `host`, which lets notched displays move it
    /// below the camera housing.
    pub fn with_top_offset(scene: &Scene, host: Rect, top_offset: u32) -> Self {
        Self::with_options(
            scene,
            host,
            HudOptions {
                top_offset,
                scale: None,
            },
        )
    }

    pub fn with_options(scene: &Scene, host: Rect, options: HudOptions) -> Self {
        let requested = options
            .scale
            .filter(|s| s.is_finite())
            .unwrap_or(1.)
            .clamp(0.5, 3.);
        // Preserve the two-row layout on narrow monitors. Below its minimum
        // width shrink the entire drawing, including hit regions, together.
        let scale = requested.min(host.width as f32 / 280.);
        let available = ((host.width as f32 / scale).floor() as u32).max(280);
        let paused = scene.pill == PillState::Paused;
        let review = matches!(scene.pill, PillState::Reviewing(_));
        let stopped = scene.pill == PillState::Terminated;
        let width = match &scene.pill {
            PillState::Reviewing(_) => 656,
            PillState::Paused => 672,
            PillState::Terminated => 148,
            _ => 512,
        }
        .min(available);
        // Keep the countdown and review summary on their own rows if the
        // controls would crowd them out.
        let stacked = !stopped && (width < 460 || ((review || paused) && width < 600));
        let height = match (review, stacked) {
            (true, true) => 120,
            (true, false) => 76,
            (false, true) => 98,
            (false, false) => 56,
        };
        let scale = scale.min(host.height as f32 / height as f32);
        let px = |v: u32| (v as f32 * scale).round() as u32;
        let w = px(width).min(host.width);
        let h = px(height).min(host.height);
        let bounds = Rect {
            x: host.x.saturating_add_unsigned((host.width - w) / 2),
            y: host
                .y
                .saturating_add_unsigned(options.top_offset.min(host.height - h)),
            width: w,
            height: h,
        };
        Self::logical(&scene.pill, width, height, stacked).physical(host, bounds, scale)
    }

    /// Uniformly scale the constant live frame around the center of the host.
    /// Stop stays on the same physical rectangle across active states at a
    /// fixed scale, while a DPI change rescales the whole frame together.
    pub(super) fn live(scene: &Scene, host: Rect, options: HudOptions) -> Self {
        if scene.pill == PillState::Terminated {
            return Self::with_options(scene, host, options);
        }
        let requested = options
            .scale
            .filter(|s| s.is_finite())
            .unwrap_or(1.)
            .clamp(0.5, 3.);
        let scale = requested
            .min(host.width as f32 / 280.)
            .min(host.height as f32 / STACKED_HEIGHT as f32);
        let available = ((host.width as f32 / scale).floor() as u32).max(280);
        let width = available.min(672);
        let stacked = width < 600;
        let height = if stacked { STACKED_HEIGHT } else { ROW_HEIGHT };
        let scale = scale.min(host.height as f32 / height as f32);
        let px = |n: u32| (n as f32 * scale).round() as u32;
        let w = px(width).min(host.width);
        let h = px(height).min(host.height);
        let bounds = Rect {
            x: host
                .x
                .saturating_add_unsigned((host.width.saturating_sub(w)) / 2),
            y: host
                .y
                .saturating_add_unsigned(options.top_offset.min(host.height.saturating_sub(h))),
            width: w,
            height: h,
        };
        let mut logical = Self::logical(&scene.pill, width, height, stacked);
        logical.pause = matches!(scene.pill, PillState::Listening | PillState::Running);
        logical.physical(host, bounds, scale)
    }

    fn physical(self, host: Rect, bounds: Rect, scale: f32) -> Self {
        let px = |n: u32| (n as f32 * scale).round() as u32;
        // Round edges, so adjacent rectangles never overlap at fractional DPI.
        let physical = |r: Rect| {
            let x = px(r.x as u32);
            let y = px(r.y as u32);
            Rect {
                x: x as i32,
                y: y as i32,
                width: px(r.x as u32 + r.width) - x,
                height: px(r.y as u32 + r.height) - y,
            }
        };
        let regions = self;
        Self {
            bounds,
            host,
            scale,
            orb: physical(regions.orb),
            status: physical(regions.status),
            editor: regions.editor.map(physical),
            settings: None,
            microphone: None,
            display: None,
            hovered: None,
            dock_button: None,
            undock: false,
            bar: false,
            stop: regions.stop.map(physical),
            pause: regions.pause,
            resume: regions.resume.map(physical),
            confirm: regions.confirm.map(physical),
            cancel: regions.cancel.map(physical),
        }
    }

    fn logical(state: &PillState, width: u32, height: u32, stacked: bool) -> Self {
        let paused = *state == PillState::Paused;
        let stopped = *state == PillState::Terminated;
        let review = matches!(state, PillState::Reviewing(_));
        let center = if stacked {
            height as i32 - ROW_HEIGHT as i32 / 2
        } else {
            height as i32 / 2
        };
        let mut edge = width as i32 - 10;
        let mut control = |w: i32, h: i32| {
            edge -= w;
            let rect = Rect {
                x: edge,
                y: center - h / 2,
                width: w as u32,
                height: h as u32,
            };
            edge -= CONTROL_GAP;
            rect
        };
        let stop = (!stopped).then(|| control(ICON_SIDE, ICON_SIDE));
        let cancel = review.then(|| control(74, 36));
        let confirm = review.then(|| control(88, 36));
        let resume = paused.then(|| control(ICON_SIDE, ICON_SIDE));
        let status_height = if stacked { ROW_HEIGHT } else { height };
        let orb = Rect {
            x: 8,
            y: (status_height as i32 - 36) / 2,
            width: 32,
            height: 36,
        };
        let mut status = Rect {
            x: 44,
            y: 0,
            width: if stacked {
                width.saturating_sub(54)
            } else {
                (edge - 44).max(0) as u32
            },
            height: status_height,
        };
        let editor = if review || stopped {
            None
        } else if stacked {
            Some(Rect {
                x: 10,
                y: center - 18,
                width: (edge - 10).max(0) as u32,
                height: 36,
            })
        } else {
            let label = if *state == PillState::Editing {
                148
            } else {
                80
            };
            status.width = label.min(status.width.saturating_sub(104));
            let x = status.x + status.width as i32 + 8;
            Some(Rect {
                x,
                y: center - 18,
                width: (edge - x).max(0) as u32,
                height: 36,
            })
        };
        Self {
            bounds: Rect {
                x: 0,
                y: 0,
                width,
                height,
            },
            host: Rect {
                x: 0,
                y: 0,
                width,
                height,
            },
            scale: 1.,
            orb,
            status,
            editor,
            settings: None,
            microphone: None,
            display: None,
            hovered: None,
            dock_button: None,
            undock: false,
            bar: false,
            stop,
            pause: false,
            resume,
            confirm,
            cancel,
        }
    }

    pub(super) fn collapse(&mut self) {
        let px = |n: f32| (n * self.scale).round().max(1.) as u32;
        let width = px(144.).min(self.host.width);
        self.bounds = Rect {
            x: self
                .host
                .x
                .saturating_add_unsigned((self.host.width - width) / 2),
            y: self.host.y,
            width,
            height: px(7.).min(self.host.height),
        };
        self.bar = true;
        self.stop = None;
        self.resume = None;
        self.settings = None;
        self.editor = None;
        self.orb.width = 0;
    }

    pub(super) fn configure_icons(&mut self, settings: bool, dock: bool, mic: bool, display: bool) {
        let (Some(input), Some(stop)) = (&mut self.editor, self.stop) else {
            return;
        };
        // Pack the optional icons from the right. On narrow screens they
        // share the status row, leaving the command row free for text.
        let stacked = input.y > self.orb.y;
        let gap = (CONTROL_GAP as f32 * self.scale).round() as i32;
        let mut edge = if stacked {
            stop.x + stop.width as i32
        } else {
            self.resume.unwrap_or(stop).x - gap
        };
        let mut icon = || {
            let x = edge - stop.width as i32;
            edge = x - gap;
            Rect {
                x,
                y: if stacked {
                    (self.status.height.saturating_sub(stop.height) / 2) as i32
                } else {
                    stop.y
                },
                ..stop
            }
        };
        self.settings = settings.then(&mut icon);
        self.dock_button = dock.then(&mut icon);
        self.microphone = mic.then(&mut icon);
        self.display = display.then(icon);
        let row = if stacked { &mut self.status } else { input };
        row.width = (edge - row.x).max(0) as u32;
    }

    pub(super) fn hover(&self, state: &PillState, (x, y): (i32, i32)) -> Option<Rect> {
        if self.bar || !self.bounds.contains(x, y) {
            return None;
        }
        let orb = !matches!(
            state,
            PillState::Offline | PillState::Reviewing(_) | PillState::Terminated
        );
        [
            self.microphone,
            self.display,
            self.settings,
            self.dock_button,
            self.resume,
            self.stop,
            self.confirm,
            self.cancel,
            orb.then_some(self.orb),
        ]
        .into_iter()
        .flatten()
        .find(|r| r.contains(x - self.bounds.x, y - self.bounds.y))
    }

    pub(super) fn badge(&self, text: &str) -> Rect {
        let scale = self.scale;
        let gap = (10. * scale).round() as i32;
        let width = (((text.chars().count().min(32) as f32 * 10. + 28.) * scale).round() as u32)
            .min(self.host.width);
        let height = ((32. * scale).round() as u32).min(self.host.height);
        let b = self.bounds;
        let max_x = self.host.x.saturating_add_unsigned(self.host.width - width);
        let max_y = self
            .host
            .y
            .saturating_add_unsigned(self.host.height - height);
        let x =
            b.x.saturating_add((b.width as i32 - width as i32) / 2)
                .clamp(self.host.x, max_x);
        let below_edge = b.y.saturating_add_unsigned(b.height);
        let above = b.y.saturating_sub_unsigned(height).saturating_sub(gap);
        let y = if below_edge.saturating_add(gap) <= max_y {
            below_edge.saturating_add(gap)
        } else if below_edge <= max_y {
            max_y
        } else if above >= self.host.y {
            above
        } else if b.y.saturating_sub_unsigned(height) >= self.host.y {
            self.host.y
        } else {
            above.max(self.host.y)
        };
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    pub(super) fn interactive(&self, state: &PillState) -> InteractiveLayout {
        let local_and_screen = |r: Rect| {
            (
                r,
                Rect {
                    x: self.bounds.x.saturating_add(r.x),
                    y: self.bounds.y.saturating_add(r.y),
                    ..r
                },
            )
        };
        InteractiveLayout {
            display: self.display,
            microphone: self.microphone,
            settings: self.settings,
            dock_button: self.dock_button,
            undock: self.undock,
            bounds: self.bounds,
            editor: self.editor,
            resume: self.resume,
            orb: self.orb,
            orb_action: match state {
                PillState::Reviewing(_) | PillState::Terminated | PillState::Offline => {
                    OrbAction::None
                }
                PillState::Paused => OrbAction::Resume,
                _ => OrbAction::Edit,
            },
            stop: self.stop.map(local_and_screen),
            pause: self.pause,
            confirm: self.confirm.map(local_and_screen),
            cancel: self.cancel,
            review_id: match state {
                PillState::Reviewing(p) => Some(p.review_id),
                _ => None,
            },
        }
    }

    pub fn hit_test(
        &self,
        state: &PillState,
        x: i32,
        y: i32,
        now: Instant,
    ) -> Option<OverlayEvent> {
        use OverlayEvent::*;
        if x < 0 || y < 0 || x as u32 >= self.bounds.width || y as u32 >= self.bounds.height {
            return None;
        }
        let hit = |r: Option<Rect>| r.is_some_and(|rect| rect.contains(x, y));
        if hit(self.stop) {
            return Some(if self.pause {
                PauseClicked
            } else {
                StopClicked
            });
        }
        if *state == PillState::Editing {
            return (!hit(self.editor)).then_some(CancelEdit);
        }
        if let PillState::Reviewing(p) = state {
            if hit(self.cancel) || (hit(self.confirm) && p.deadline <= now) {
                return Some(CancelClicked(p.review_id));
            }
            if hit(self.confirm) {
                return Some(ConfirmClicked(p.review_id));
            }
            return None;
        }
        if hit(self.resume) || (self.orb.contains(x, y) && *state == PillState::Paused) {
            return Some(ResumeClicked);
        }
        if !matches!(state, PillState::Terminated | PillState::Offline)
            && (hit(self.editor) || self.orb.contains(x, y))
        {
            return Some(BeginEdit);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene() -> Scene {
        Scene {
            revision: 0,
            bounds: Rect {
                x: 0,
                y: 0,
                width: 1512,
                height: 982,
            },
            shapes: vec![],
            pill: PillState::Ready,
        }
    }

    #[test]
    fn top_offset_moves_the_pill_below_a_notch() {
        let workspace = Rect {
            x: 0,
            y: 0,
            width: 1512,
            height: 982,
        };
        assert_eq!(PillLayout::new(&scene(), workspace).bounds.y, 18);
        // ~32pt notch at 2x plus a small gap.
        assert_eq!(
            PillLayout::with_top_offset(&scene(), workspace, 72)
                .bounds
                .y,
            72
        );
    }

    #[test]
    fn pill_docks_on_the_host_display_not_the_virtual_desktop() {
        // A 1920x1080 primary beside a taller portrait display: the union
        // is 3000x1920, but the Pill must stay on the primary even with a
        // large offset, never in the dead space below it.
        let host = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let layout = PillLayout::with_top_offset(&scene(), host, 10_000);
        assert_eq!(layout.bounds.y + layout.bounds.height as i32, 1080);
        assert!(layout.bounds.x >= host.x);
        assert!(layout.bounds.x + layout.bounds.width as i32 <= host.x + host.width as i32);
    }

    #[test]
    fn top_offset_is_clamped_inside_the_workspace() {
        let workspace = Rect {
            x: 10,
            y: 20,
            width: 800,
            height: 100,
        };
        let layout = PillLayout::with_top_offset(&scene(), workspace, 10_000);
        assert_eq!(layout.bounds.y + layout.bounds.height as i32, 120);
    }

    #[test]
    fn fractional_edges_and_safe_area_stay_in_backing_pixels() {
        let now = Instant::now();
        for scale in [0.5, 0.75, 1., 1.25, 1.5, 2., 2.5, 3.] {
            for width in [160, 280, 320, 511, 2560] {
                let host = Rect {
                    x: -2800,
                    y: 430,
                    width,
                    height: 1440,
                };
                let options = HudOptions {
                    top_offset: 76 + 18,
                    scale: Some(scale),
                };
                for pill in [
                    PillState::Running,
                    PillState::Editing,
                    PillState::Paused,
                    PillState::Reviewing(ReviewPrompt {
                        review_id: 1,
                        summary: String::new(),
                        deadline: now,
                    }),
                ] {
                    let s = Scene { pill, ..scene() };
                    let l = PillLayout::with_options(&s, host, options);
                    assert_eq!(l.bounds.y, 524);
                    assert!(
                        l.bounds.x >= host.x
                            && l.bounds.x + l.bounds.width as i32 <= host.x + width as i32
                    );
                    let mut edge = 0;
                    for r in [l.editor, l.resume, l.confirm, l.cancel, l.stop]
                        .into_iter()
                        .flatten()
                    {
                        assert!(r.x >= edge && r.width > 0);
                        edge = r.x + r.width as i32;
                        assert!(edge <= l.bounds.width as i32);
                    }
                    let r = l.stop.unwrap();
                    assert_eq!(
                        l.hit_test(&s.pill, edge - 1, r.y, now),
                        Some(OverlayEvent::StopClicked)
                    );
                    assert_eq!(
                        l.hit_test(&s.pill, edge, r.y, now),
                        (s.pill == PillState::Editing).then_some(OverlayEvent::CancelEdit)
                    );
                }
            }
        }
    }

    #[test]
    fn unit_scale_keeps_original_modes_and_browser_click() {
        for (pill, w, h) in [
            (PillState::Ready, 512, 56),
            (PillState::Editing, 512, 56),
            (PillState::Paused, 672, 56),
            (PillState::Terminated, 148, 56),
            (
                PillState::Reviewing(ReviewPrompt {
                    review_id: 1,
                    summary: String::new(),
                    deadline: Instant::now(),
                }),
                656,
                76,
            ),
        ] {
            let s = Scene { pill, ..scene() };
            let l = PillLayout::new(&s, s.bounds);
            let unit = PillLayout::with_options(
                &s,
                s.bounds,
                HudOptions {
                    scale: Some(1.),
                    ..Default::default()
                },
            );
            assert_eq!((l.bounds.width, l.bounds.height), (w, h));
            assert_eq!(
                (l.bounds, l.stop, l.editor),
                (unit.bounds, unit.stop, unit.editor)
            );
            if w == 512 {
                assert!(l.editor.unwrap().contains(240, 28));
            }
        }
    }

    #[test]
    fn compact_icons_share_spacing_and_input_fills_the_row() {
        for width in [280, 599, 600, 1920] {
            for scale in [1., 1.25, 1.5, 2.] {
                let s = Scene {
                    pill: PillState::Paused,
                    ..scene()
                };
                let host = Rect {
                    width: (width as f32 * scale) as u32,
                    height: 1080,
                    ..s.bounds
                };
                let mut l = PillLayout::live(
                    &s,
                    host,
                    HudOptions {
                        scale: Some(scale),
                        ..Default::default()
                    },
                );
                l.configure_icons(true, true, true, true);
                let display = l.display.unwrap();
                let mic = l.microphone.unwrap();
                let input = l.editor.unwrap();
                let dock = l.dock_button.unwrap();
                let gear = l.settings.unwrap();
                let resume = l.resume.unwrap();
                let stop = l.stop.unwrap();
                let gap = (4. * scale) as i32;
                let right = |r: Rect| r.x + r.width as i32;
                for r in [display, mic, dock, gear, resume, stop] {
                    assert_eq!(r.width, (32. * scale) as u32);
                    assert_eq!(r.width, r.height);
                }
                assert_eq!(right(dock) + gap, gear.x);
                assert_eq!(right(mic) + gap, dock.x);
                assert_eq!(right(display) + gap, mic.x);
                assert_eq!(
                    l.hover(&s.pill, (l.bounds.x + mic.x, l.bounds.y + mic.y)),
                    Some(mic)
                );
                assert_eq!(right(resume) + gap, stop.x);
                if width < 600 {
                    assert_eq!(l.bounds.height, (92. * scale) as u32);
                    assert_eq!(right(input) + gap, resume.x);
                    assert_eq!(right(l.status) + gap, display.x);
                    assert!(gear.y + gear.height as i32 <= input.y);
                } else {
                    assert_eq!(l.bounds.height, (48. * scale) as u32);
                    assert_eq!(right(input) + gap, display.x);
                    assert_eq!(right(gear) + gap, resume.x);
                    assert_eq!(gear.y, stop.y);
                }
            }
        }
    }

    #[test]
    fn narrow_review_uses_seconds_and_badge_moves_above_bottom_dock() {
        let now = Instant::now();
        let pill = PillState::Reviewing(ReviewPrompt {
            review_id: 1,
            summary: String::new(),
            deadline: now + std::time::Duration::from_millis(4200),
        });
        let host = Rect {
            x: -470,
            y: 200,
            width: 280,
            height: 460,
        };
        let s = Scene { pill, ..scene() };
        let layout = PillLayout::live(
            &s,
            host,
            HudOptions {
                top_offset: u32::MAX,
                scale: Some(1.),
            },
        );
        assert_eq!(layout.bounds.width, 280);
        assert_eq!(s.pill.review_timer(now, true).as_deref(), Some("5s"));
        let b = layout.badge("Ctrl+Alt+Shift+VeryLongShortcut");
        assert!(b.x >= host.x && b.x + b.width as i32 <= host.x + host.width as i32);
        assert!(b.y >= host.y && b.y + (b.height as i32) < layout.bounds.y);
    }

    #[test]
    fn high_scale_badge_shrinks_gap_instead_of_overlapping_pill_when_space_remains_below() {
        let host = Rect {
            x: 0,
            y: 0,
            width: 840,
            height: 480,
        };
        let s = Scene {
            pill: PillState::Running,
            bounds: host,
            ..scene()
        };
        let layout = PillLayout::live(
            &s,
            host,
            HudOptions {
                top_offset: 0,
                scale: Some(3.),
            },
        );
        let b = layout.badge("Ctrl+A");
        assert!(b.x >= host.x && b.x + b.width as i32 <= host.x + host.width as i32);
        assert!(b.y >= layout.bounds.y + layout.bounds.height as i32);
        assert!(b.y + b.height as i32 <= host.y + host.height as i32);
    }
}
