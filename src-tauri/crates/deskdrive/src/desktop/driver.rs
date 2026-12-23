//! Native drivers speak physical pixels. This module owns observation identity,
//! serialization of primitives, and the lifetime of synthetic inputs.

use std::{
    collections::VecDeque,
    sync::{
        Mutex,
        atomic::{AtomicI32, AtomicU64, Ordering},
    },
    time::Duration,
};

use super::*;

const HISTORY_LEN: usize = 16;

pub(super) trait Driver: Clone + Send + Sync + 'static {
    const CHECK_CLICK: bool = false;
    fn core(&self) -> &DesktopCore;
    fn capture_source(&self) -> CaptureSource {
        CaptureSource::configured()
    }
    fn capture_bounds(&self, monitors: &[MonitorInfo], bounds: Rect) -> Result<Rect, DesktopError> {
        area(
            self,
            monitors,
            bounds,
            crate::performance::current().map_or(0, |p| p.region),
        )
    }
    fn target_current(&self) -> bool {
        true
    }
    fn monitors(&self) -> Result<Vec<MonitorInfo>, DesktopError>;
    fn capture(&self, bounds: Rect) -> Result<RgbaImage, DesktopError>;
    fn active_window(&self) -> Result<Option<WindowInfo>, DesktopError>;
    fn pointer(&self) -> Result<Option<(i32, i32, bool, bool)>, DesktopError>;
    fn move_to(&self, x: i32, y: i32) -> Result<(), DesktopError>;
    fn button(&self, button: MouseButton, pressed: bool) -> Result<(), DesktopError>;
    fn click_count(&self, _count: u8) {}
    fn wheel(&self, delta: i32) -> Result<(), DesktopError>;
    fn key(&self, key: &str, pressed: bool) -> Result<(), DesktopError>;
    fn type_text(&self, text: &str) -> impl Future<Output = Result<(), DesktopError>> + Send;
    fn input_events(&self) -> BoxStream<'static, Result<InputEvent, DesktopError>>;
    fn caps(&self) -> Capabilities;
    fn capture_backend(&self) -> Option<&'static str> {
        None
    }
    fn host_tabs(&self, _window: &WindowInfo) -> Option<super::BrowserTabs> {
        None
    }
    fn record(&self, _primitive: Primitive) {}
}

pub(super) async fn type_chars(
    text: &str,
    mut send: impl FnMut(char) -> Result<(), DesktopError>,
) -> Result<(), DesktopError> {
    for ch in text.chars() {
        send(ch)?;
        tokio::task::yield_now().await;
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct DesktopCore {
    scope_revision: AtomicU64,
    history: Mutex<VecDeque<Observation>>,
    sequence: AtomicU64,
    actions: tokio::sync::Mutex<()>,
    interrupt: Mutex<CancellationToken>,
    held: Mutex<Vec<Held>>,
    scroll: AtomicI32,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Held {
    Button(MouseButton),
    Key(String),
}

impl Held {
    fn send(&self, driver: &impl Driver, down: bool) -> Result<(), DesktopError> {
        match self {
            Self::Button(b) => driver.button(*b, down),
            Self::Key(k) => driver.key(k, down),
        }
    }
}

impl DesktopCore {
    #[cfg(windows)]
    pub(super) fn invalidate_scope(&self) {
        let mut history = self.history.lock().unwrap();
        self.scope_revision.fetch_add(1, Ordering::Release);
        history.clear();
    }

    pub(super) fn wheel(&self, delta: i32) {
        self.scroll.fetch_add(delta, Ordering::Relaxed);
    }

    pub(super) fn observations(&self) -> Vec<Observation> {
        self.history.lock().unwrap().iter().cloned().collect()
    }

    pub(super) fn held(&self) -> Vec<Held> {
        self.held.lock().unwrap().clone()
    }

    fn release(&self, driver: &impl Driver) -> Result<(), DesktopError> {
        let mut held = self.held.lock().unwrap();
        let mut error = None;
        // Release in reverse press order. A failed release must not strand the
        // other inputs, and stays tracked for a subsequent release attempt.
        for i in (0..held.len()).rev() {
            match held[i].send(driver, false) {
                Ok(()) => {
                    held.remove(i);
                }
                Err(e) => error = Some(e),
            }
        }
        driver.click_count(0);
        error.map_or(Ok(()), Err)
    }

    fn resolve(&self, id: u64, monitors: &[MonitorInfo]) -> Result<Rect, DesktopError> {
        let mut history = self.history.lock().unwrap();
        let changed = history
            .iter()
            .any(|o| o.observation_id == id && o.monitors != monitors);
        history.retain(|o| o.monitors == monitors);
        if !history.iter().any(|o| o.observation_id == id) {
            crate::debug::event(
                "Stale",
                if changed {
                    "monitor_changed"
                } else {
                    "observation_expired"
                },
            );
        }
        history
            .iter()
            .find(|o| o.observation_id == id)
            .map(|o| o.bounds)
            .ok_or(DesktopError::StaleObservation(id))
    }
}

#[cfg(windows)]
#[test]
fn display_picker_follows_window_center_and_rejects_prior_frames() {
    let left = Rect {
        x: -640,
        y: 0,
        width: 640,
        height: 480,
    };
    let right = Rect { x: 0, ..left };
    let monitors = vec![
        MonitorInfo {
            id: "left".into(),
            bounds: left,
            scale_factor: 1.5,
            primary: false,
        },
        MonitorInfo {
            id: "primary".into(),
            bounds: right,
            scale_factor: 1.,
            primary: true,
        },
    ];
    let desktop = FakeDesktop::with_monitors(monitors.clone()).unwrap();
    let frame = observe(&desktop, CaptureRequest::default()).unwrap();
    desktop.set_active_window(Some(WindowInfo {
        id: "test".into(),
        app: None,
        title: String::new(),
        bounds: Some(Rect { x: -400, ..left }),
    }));
    assert_eq!(area(&desktop, &monitors, frame.bounds, 1).unwrap(), left);
    desktop.core().invalidate_scope();
    assert!(matches!(
        desktop.core().resolve(frame.observation_id, &monitors),
        Err(DesktopError::StaleObservation(_))
    ));
}

pub(super) fn area(
    driver: &impl Driver,
    monitors: &[MonitorInfo],
    bounds: Rect,
    region: u8,
) -> Result<Rect, DesktopError> {
    let unavailable = || DesktopError::Unavailable("Selected capture area unavailable".into());
    let rect = match region {
        1 | 2 => {
            let w = driver
                .active_window()?
                .and_then(|w| w.bounds)
                .ok_or_else(unavailable)?;
            if region == 2 {
                w
            } else {
                let cx = w.x.saturating_add_unsigned(w.width / 2);
                let cy = w.y.saturating_add_unsigned(w.height / 2);
                monitors
                    .iter()
                    .find(|m| m.bounds.contains(cx, cy))
                    .ok_or_else(unavailable)?
                    .bounds
            }
        }
        3 => {
            let (x, y, ..) = driver.pointer()?.ok_or_else(unavailable)?;
            Rect {
                x: x.saturating_sub(480),
                y: y.saturating_sub(360),
                width: 960,
                height: 720,
            }
        }
        _ => return Ok(bounds),
    };
    clip(rect, bounds)
}

pub(super) fn clip(rect: Rect, bounds: Rect) -> Result<Rect, DesktopError> {
    let x = rect.x.max(bounds.x);
    let y = rect.y.max(bounds.y);
    let right = rect
        .x
        .saturating_add_unsigned(rect.width)
        .min(bounds.x.saturating_add_unsigned(bounds.width));
    let bottom = rect
        .y
        .saturating_add_unsigned(rect.height)
        .min(bounds.y.saturating_add_unsigned(bounds.height));
    if right <= x || bottom <= y {
        return Err(DesktopError::Unavailable(
            "Selected capture area unavailable".into(),
        ));
    }
    Ok(Rect {
        x,
        y,
        width: right.abs_diff(x),
        height: bottom.abs_diff(y),
    })
}

fn observe(driver: &impl Driver, request: CaptureRequest) -> Result<Observation, DesktopError> {
    let revision = driver.core().scope_revision.load(Ordering::Acquire);
    let monitors = driver.monitors()?;
    let bounds = CoordinateMapper::new(monitors.clone())?.bounds(request.monitor_id.as_deref())?;
    let prefs = crate::performance::current();
    let source = match driver.capture_source() {
        CaptureSource::Desktop if request.monitor_id.is_some() => CaptureSource::Monitor,
        kind => kind,
    };
    let bounds = driver.capture_bounds(&monitors, bounds)?;
    let (w, h) = request.max_size.unwrap_or((bounds.width, bounds.height));
    if w == 0 || h == 0 {
        return Err(DesktopError::InvalidInput(format!("max_size {w}x{h}")));
    }

    let frame = driver.capture(bounds)?;
    let captured_at = Instant::now();
    let active_window = driver.active_window()?;
    if frame.dimensions() != (bounds.width, bounds.height) || monitors != driver.monitors()? {
        return Err(DesktopError::Backend("capture geometry".into()));
    }
    let pointer = driver.pointer()?.and_then(|(x, y, left, right)| {
        Some(PointerState {
            point: NormPoint::from_pixel(bounds, x, y).ok()?,
            left,
            right,
            scroll: driver.core().scroll.swap(0, Ordering::Relaxed),
        })
    });
    let frame = if frame.width() > w || frame.height() > h {
        let scale =
            (f64::from(w) / f64::from(frame.width())).min(f64::from(h) / f64::from(frame.height()));
        let scaled = |n| (f64::from(n) * scale).round().max(1.0) as u32;
        image::imageops::resize(
            &frame,
            scaled(frame.width()),
            scaled(frame.height()),
            image::imageops::FilterType::Triangle,
        )
    } else {
        frame
    };
    let core = driver.core();
    let mut history = core.history.lock().unwrap();
    if revision != core.scope_revision.load(Ordering::Acquire) {
        return Err(DesktopError::Unavailable(
            "Capture selection changed".into(),
        ));
    }
    let frame = if prefs.is_some_and(|p| p.reuse)
        && let Some(old) = history.back()
        && old.source == source
        && old.bounds == bounds
        && old.active_window == active_window
        && old.monitors == monitors
        && *old.frame == frame
    {
        crate::performance::count("Capture reused");
        old.frame.clone()
    } else {
        crate::performance::count("Capture new");
        Arc::new(frame)
    };
    let obs = Observation {
        source,
        observation_id: core.sequence.fetch_add(1, Ordering::Relaxed) + 1,
        captured_at,
        bounds,
        frame,
        monitors,
        active_window,
        pointer,
    };
    history.retain(|o| o.monitors == obs.monitors);
    if history.len() == HISTORY_LEN {
        history.pop_front();
    }
    history.push_back(obs.clone());
    Ok(obs)
}

// Compare a small physical-pixel patch, ignoring unrelated animation elsewhere.
// Clip at the capture edge, including windows on negative-origin monitors.
pub(crate) fn click_patch(bounds: Rect, (x, y): (i32, i32)) -> Rect {
    let left = x.abs_diff(bounds.x).min(12);
    let top = y.abs_diff(bounds.y).min(12);
    Rect {
        x: x.saturating_sub_unsigned(left),
        y: y.saturating_sub_unsigned(top),
        width: left + (bounds.width - x.abs_diff(bounds.x)).min(13),
        height: top + (bounds.height - y.abs_diff(bounds.y)).min(13),
    }
}

fn patch_matches(frame: &RgbaImage, bounds: Rect, patch: Rect, fresh: &RgbaImage) -> bool {
    if frame.dimensions() != (bounds.width, bounds.height)
        || fresh.dimensions() != (patch.width, patch.height)
    {
        return false;
    }
    let dx = patch.x.abs_diff(bounds.x);
    let dy = patch.y.abs_diff(bounds.y);
    let mut changed = 0;
    for (x, y, pixel) in fresh.enumerate_pixels() {
        let old = frame.get_pixel(dx + x, dy + y);
        if (0..3).any(|c| old[c].abs_diff(pixel[c]) > 24) {
            changed += 1;
            if changed * 100 > patch.width * patch.height * 3 {
                return false;
            }
        }
    }
    true
}

/// Drop runs on task abort too, including while a drag is asleep between samples.
struct Action<'a, D: Driver> {
    driver: &'a D,
    token: CancellationToken,
    interrupted: CancellationToken,
    armed: bool,
    dispatched: std::sync::atomic::AtomicBool,
}

impl<D: Driver> Drop for Action<'_, D> {
    fn drop(&mut self) {
        if self.armed {
            let _ = self.driver.core().release(self.driver);
        }
    }
}

impl<D: Driver> Action<'_, D> {
    fn check(&self) -> Result<(), DesktopError> {
        if self.token.is_cancelled() || self.interrupted.is_cancelled() {
            Err(DesktopError::Cancelled)
        } else {
            Ok(())
        }
    }

    fn set(&self, input: Held, pressed: bool) -> Result<(), DesktopError> {
        let mut held = self.driver.core().held.lock().unwrap();
        let button = matches!(input, Held::Button(_));
        self.check()?;
        if pressed {
            if held.contains(&input) {
                return Err(DesktopError::InvalidInput(format!("duplicate {input:?}")));
            }
            self.dispatched
                .store(true, std::sync::atomic::Ordering::Relaxed);
            input.send(self.driver, true)?;
            if button {
                crate::debug::event("Input dispatch", "Mouse down delivered");
            }
            held.push(input);
        } else {
            input.send(self.driver, false)?;
            if button {
                crate::debug::event("Input dispatch", "Mouse up delivered");
            }
            held.retain(|v| v != &input);
        }
        Ok(())
    }

    fn reject(&self, id: u64, reason: &'static str) -> DesktopError {
        crate::debug::event("Stale", reason);
        if self.driver.capture_backend() == Some("Win32") {
            DesktopError::TargetRejected(reason)
        } else {
            DesktopError::StaleObservation(id)
        }
    }

    fn check_focus(&self, id: u64) -> Result<(), DesktopError> {
        if !self.driver.target_current() {
            return Err(self.reject(id, "focus_changed"));
        }
        if crate::performance::current().is_some() || self.driver.capture_backend() == Some("Win32")
        {
            let current = self.driver.active_window()?;
            let history = self.driver.core().history.lock().unwrap();
            let Some(o) = history.iter().find(|o| o.observation_id == id) else {
                return Err(self.reject(id, "observation_expired"));
            };
            if o.source != self.driver.capture_source()
                && !(o.source == CaptureSource::Monitor
                    && self.driver.capture_source() == CaptureSource::Desktop)
            {
                return Err(self.reject(id, "capture_changed"));
            }
            match (&o.active_window, &current) {
                (Some(a), Some(b)) if a.id != b.id => return Err(self.reject(id, "focus_changed")),
                (Some(a), Some(b)) if a.app != b.app => {
                    return Err(self.reject(id, "window_changed"));
                }
                (Some(a), Some(b)) if a.bounds != b.bounds => {
                    return Err(self.reject(id, "window_moved"));
                }
                (Some(_), Some(_)) => (),
                (None, None) if self.driver.capture_backend() != Some("Win32") => (),
                _ => return Err(self.reject(id, "focus_changed")),
            }
        }
        Ok(())
    }

    fn resolve_current(&self, id: u64) -> Result<Rect, DesktopError> {
        self.driver.core().resolve(id, &self.driver.monitors()?)
    }

    fn motion(&self, point: (i32, i32)) -> Result<(), DesktopError> {
        self.check()?;
        self.dispatched
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.driver.move_to(point.0, point.1)?;
        if crate::debug::enabled() {
            crate::debug::motion(
                point,
                self.driver
                    .pointer()
                    .ok()
                    .flatten()
                    .map(|(x, y, _, _)| (x, y)),
            );
        }
        crate::models::motor::telemetry::record_first_motion();
        Ok(())
    }

    async fn wait_until(&self, deadline: Instant) -> Result<(), DesktopError> {
        tokio::select! {
            biased;
            _ = self.token.cancelled() => Err(DesktopError::Cancelled),
            _ = self.interrupted.cancelled() => Err(DesktopError::Cancelled),
            _ = tokio::time::sleep_until(deadline) => Ok(()),
        }
    }

    async fn glide_to(
        &self,
        id: u64,
        target: (i32, i32),
        monitors: &[MonitorInfo],
    ) -> Result<(), DesktopError> {
        let Some((x, y, ..)) = self.driver.pointer()? else {
            return self.motion(target);
        };
        if (x, y) == target {
            crate::debug::motion(target, Some(target));
            return Ok(());
        }
        let dx = f64::from(target.0) - f64::from(x);
        let dy = f64::from(target.1) - f64::from(y);
        if dx.hypot(dy) <= 3.0 {
            return self.motion(target);
        }
        self.travel(id, (x, y), target, monitors).await
    }

    async fn travel(
        &self,
        id: u64,
        from: (i32, i32),
        to: (i32, i32),
        monitors: &[MonitorInfo],
    ) -> Result<(), DesktopError> {
        if from == to {
            return Ok(());
        }
        let dx = f64::from(to.0) - f64::from(from.0);
        let dy = f64::from(to.1) - f64::from(from.1);
        let duration_ms = (90.0 + 0.20 * dx.hypot(dy)).clamp(90.0, 220.0).round() as u64;
        let duration_ms =
            crate::performance::current().map_or(duration_ms, |p| u64::from(p.glide_ms.min(250)));
        if duration_ms == 0 {
            self.resolve_current(id)?;
            return self.motion(to);
        }
        let steps = (duration_ms * 60).div_ceil(1000).max(1);
        let started = Instant::now();
        let mut last = from;
        for i in 1..=steps {
            // Anchor every sample to the start so a slow backend never accumulates delay.
            let nanos = u128::from(duration_ms) * 1_000_000 * u128::from(i) / u128::from(steps);
            let deadline = started + Duration::from_nanos(nanos as u64);
            if i < steps && Instant::now() > deadline {
                continue;
            }
            self.wait_until(deadline).await?;
            if i == steps {
                break;
            }

            let t = i as f64 / steps as f64;
            let eased = 1.0 - (1.0 - t).powi(2);
            let point = (
                (f64::from(from.0) + dx * eased).round() as i32,
                (f64::from(from.1) + dy * eased).round() as i32,
            );
            if point == last || point == to {
                continue;
            }
            if !monitors.is_empty() && !monitors.iter().any(|m| m.bounds.contains(point.0, point.1))
            {
                continue;
            }
            self.motion(point)?;
            last = point;
        }
        // The display layout may have changed while this action was asleep.
        self.resolve_current(id)?;
        self.motion(to)
    }

    async fn run(&self, id: u64, p: &Primitive) -> Result<(), DesktopError> {
        self.check()?;
        let monitors = self.driver.monitors()?;
        let bounds = self.driver.core().resolve(id, &monitors)?;
        if !matches!(p, Primitive::Release { .. }) {
            self.check_focus(id)?;
        }
        if crate::debug::enabled() {
            crate::debug::action(id, bounds, p);
        }
        // The virtual desktop is a bounding rectangle. Its empty areas cannot
        // receive input, and Windows may snap the cursor onto another display.
        let destination = |point: NormPoint| {
            let (x, y) = point.to_pixel(bounds)?;
            if !monitors.is_empty() && !monitors.iter().any(|m| m.bounds.contains(x, y)) {
                return Err(DesktopError::InvalidInput(format!(
                    "display gap ({x}, {y})"
                )));
            }
            Ok((x, y))
        };
        match p {
            Primitive::Move { point } => self.motion(destination(*point)?)?,
            Primitive::Press { button } => self.set(Held::Button(*button), true)?,
            Primitive::Release { button } => self.set(Held::Button(*button), false)?,
            Primitive::Click {
                point,
                button,
                count,
            } => {
                if *count == 0 {
                    return Err(DesktopError::InvalidInput("count=0".into()));
                }
                let target = destination(*point)?;
                let validate = D::CHECK_CLICK
                    && crate::performance::current().is_some_and(|p| p.validate_clicks);
                if validate {
                    let start = std::time::Instant::now();
                    let frame = self
                        .driver
                        .core()
                        .history
                        .lock()
                        .unwrap()
                        .iter()
                        .find(|o| o.observation_id == id)
                        .map(|o| o.frame.clone())
                        .ok_or(DesktopError::StaleObservation(id))?;
                    let patch = click_patch(bounds, target);
                    let driver = self.driver.clone();
                    let fresh = tokio::task::spawn_blocking(move || driver.capture(patch))
                        .await
                        .map_err(|e| DesktopError::Backend(e.to_string()))??;
                    self.check()?;
                    crate::debug::time("Click validation", start.elapsed());
                    if !patch_matches(&frame, bounds, patch, &fresh) {
                        crate::performance::count("Target changed");
                        return Err(self.reject(id, "target_changed"));
                    }
                    self.check_focus(id)?;
                }
                self.glide_to(id, target, &monitors).await?;
                tokio::task::yield_now().await;
                self.check()?;
                self.resolve_current(id)?;
                for i in 1..=*count {
                    if i > 1 {
                        self.wait_until(Instant::now() + Duration::from_millis(50))
                            .await?;
                        self.resolve_current(id)?;
                    }
                    self.check_focus(id)?;
                    self.resolve_current(id)?;
                    if D::CHECK_CLICK && self.driver.pointer()?.map(|p| (p.0, p.1)) != Some(target)
                    {
                        crate::performance::count("Cursor mismatch");
                        return Err(self.reject(id, "pointer_mismatch"));
                    }
                    crate::debug::event(
                        "Validation",
                        "Foreground, capture and pointer checked before mouse down",
                    );
                    self.driver.click_count(i);
                    self.set(Held::Button(*button), true)?;
                    self.set(Held::Button(*button), false)?;
                }
                self.driver.click_count(0);
            }
            Primitive::Drag { from, to, button } => {
                let from = destination(*from)?;
                let to = destination(*to)?;
                self.motion(from)?;
                self.check_focus(id)?;
                self.resolve_current(id)?;
                if D::CHECK_CLICK && self.driver.pointer()?.map(|p| (p.0, p.1)) != Some(from) {
                    return Err(self.reject(id, "pointer_mismatch"));
                }
                self.set(Held::Button(*button), true)?;
                self.travel(id, from, to, &monitors).await?;
                self.set(Held::Button(*button), false)?;
            }
            Primitive::Scroll { target, delta } => {
                self.glide_to(id, destination(*target)?, &monitors).await?;
                tokio::task::yield_now().await;
                self.check()?;
                self.resolve_current(id)?;
                for i in 0..delta.unsigned_abs() {
                    if i > 0 {
                        self.wait_until(Instant::now() + Duration::from_millis(12))
                            .await?;
                        self.resolve_current(id)?;
                    }
                    self.check()?;
                    self.check_focus(id)?;
                    self.dispatched
                        .store(true, std::sync::atomic::Ordering::Relaxed);
                    self.driver.wheel(delta.signum())?;
                    self.driver.core().wheel(delta.signum());
                }
            }
            Primitive::Key { chord } => {
                if chord.is_empty() || chord.iter().any(String::is_empty) {
                    return Err(DesktopError::InvalidInput("chord".into()));
                }
                for key in chord {
                    self.set(Held::Key(key.clone()), true)?;
                    tokio::task::yield_now().await;
                }
                for key in chord.iter().rev() {
                    self.set(Held::Key(key.clone()), false)?;
                }
            }
            Primitive::Text(text) => {
                self.dispatched
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                tokio::select! {
                    biased;
                    _ = self.token.cancelled() => return Err(DesktopError::Cancelled),
                    _ = self.interrupted.cancelled() => return Err(DesktopError::Cancelled),
                    result = self.driver.type_text(text) => result?,
                }
            }
        }
        self.check()
    }
}

impl<D: Driver> DesktopBackend for D {
    fn observe(&self, request: CaptureRequest) -> BoxFuture<'_, Result<Observation, DesktopError>> {
        let driver = self.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || observe(&driver, request))
                .await
                .map_err(|e| DesktopError::Backend(e.to_string()))?
        })
    }

    fn apply(
        &self,
        observation_id: u64,
        primitive: Primitive,
        token: CancellationToken,
    ) -> BoxFuture<'_, Result<Receipt, DesktopError>> {
        let core = self.core();
        let interrupted = core.interrupt.lock().unwrap().clone();
        Box::pin(async move {
            let _serial = core.actions.lock().await;
            let started_at = Instant::now();
            let mut action = Action {
                driver: self,
                token,
                interrupted,
                armed: true,
                dispatched: std::sync::atomic::AtomicBool::new(false),
            };
            let result = action.run(observation_id, &primitive).await;
            action.armed = false;
            if let Err(e) = result {
                if matches!(e, DesktopError::StaleObservation(_)) {
                    crate::debug::event("Stale", &e.to_string());
                }
                core.release(self)?;
                if self.capture_backend() == Some("Win32")
                    && action.dispatched.load(std::sync::atomic::Ordering::Relaxed)
                {
                    crate::debug::event("Input dispatch", "partial_dispatch");
                    return Err(DesktopError::PartialDispatch(e.to_string()));
                }
                return Err(e);
            }
            self.record(primitive);
            Ok(Receipt {
                observation_id,
                started_at,
                completed_at: Instant::now(),
            })
        })
    }

    fn events(&self) -> BoxStream<'static, Result<InputEvent, DesktopError>> {
        self.input_events()
    }

    fn release_all_inputs(&self) -> BoxFuture<'_, Result<(), DesktopError>> {
        Box::pin(async move {
            std::mem::take(&mut *self.core().interrupt.lock().unwrap()).cancel();
            self.core().release(self)
        })
    }

    fn capabilities(&self) -> Capabilities {
        self.caps()
    }

    fn capture_backend(&self) -> Option<&'static str> {
        Driver::capture_backend(self)
    }
    fn browser_tabs(&self, window: &WindowInfo) -> Option<super::BrowserTabs> {
        self.host_tabs(window)
    }
}
