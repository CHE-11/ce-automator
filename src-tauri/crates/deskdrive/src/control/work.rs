//! One in-flight operation. Only the owner polls this future, so cancellation
//! never leaves a detached task able to inject input into a later generation.
use std::future::Future;
use tokio_util::sync::CancellationToken;

use crate::{
    desktop::Primitive,
    models::{Check, Ctx, Motor, MotorGoal, OsPredicate, Verify, motor::telemetry},
};

use super::*;

fn new_active_tab(
    before: &crate::desktop::BrowserTabs,
    after: &crate::desktop::BrowserTabs,
) -> bool {
    after.ids.len() == before.ids.len() + 1
        && after.ids.contains(&after.active)
        && !before.ids.contains(&after.active)
        && before.ids.iter().all(|id| after.ids.contains(id))
}

#[test]
fn new_tab_requires_an_added_active_id() {
    use crate::desktop::BrowserTabs;
    let tabs = |active, ids: &[u32]| BrowserTabs {
        active,
        ids: ids.to_vec(),
    };
    let before = tabs(2, &[1, 2]);
    assert!(new_active_tab(&before, &tabs(3, &[1, 3, 2])));
    for after in [
        tabs(1, &[1, 2]),
        tabs(2, &[1, 2, 3]),
        tabs(3, &[1, 3]),
        tabs(3, &[1, 3, 4]),
        tabs(4, &[1, 2, 3]),
    ] {
        assert!(!new_active_tab(&before, &after));
    }
}

fn matching_center(
    screen: Rect,
    point: NormPoint,
    location: Option<(NormPoint, Rect)>,
) -> Option<NormPoint> {
    let (center, bounds) = location?;
    let (x, y) = point.to_pixel(screen).ok()?;
    bounds.contains(x, y).then_some(center)
}

#[test]
fn dual_click_requires_agreement_on_the_observed_screen() {
    let screen = Rect {
        x: -100,
        y: 0,
        width: 101,
        height: 101,
    };
    let bounds = Rect {
        x: -30,
        y: 10,
        width: 20,
        height: 10,
    };
    let center = NormPoint { x: 0.8, y: 0.15 };
    let point = NormPoint { x: 0.784, y: 0.15 };
    let hit = Some((center, bounds));
    assert_eq!(matching_center(screen, point, hit), Some(center));
    assert_eq!(matching_center(screen, point, None), None);
    assert_eq!(
        matching_center(screen, NormPoint { x: 0.9, ..point }, hit),
        None
    );
}

pub(super) struct Work {
    pub original: Arc<str>,
    pub ctx: Ctx,
    pub desktop: Arc<dyn DesktopBackend>,
    pub verify: Arc<dyn Verify>,
    pub motor: Arc<dyn Motor>,
    pub continuous: bool,
    pub partial_motion: bool,
    pub marker: Option<OverlayShape>,
    pub overlay: Arc<dyn Overlay>,
    pub capture_request: CaptureRequest,
    pub last: Option<Observation>,
}

impl Work {
    pub async fn wait<T, E: Into<ControlError>>(
        &self,
        future: impl Future<Output = Result<T, E>>,
    ) -> Result<T, ControlError> {
        tokio::select! {
            biased;
            _ = self.ctx.cancellation_token.cancelled() => Err(ModelError::Cancelled.into()),
            _ = tokio::time::sleep_until(self.ctx.deadline) => {
                self.ctx.cancellation_token.cancel();
                Err(ModelError::DeadlineExceeded.into())
            }
            result = future => result.map_err(Into::into),
        }
    }

    pub(super) async fn capture_raw(
        &self,
        request: CaptureRequest,
        stop: Option<&CancellationToken>,
    ) -> Result<Observation, ControlError> {
        if stop.is_some_and(CancellationToken::is_cancelled)
            || self.ctx.cancellation_token.is_cancelled()
        {
            return Err(ModelError::Cancelled.into());
        }
        if Instant::now() >= self.ctx.deadline {
            self.ctx.cancellation_token.cancel();
            return Err(ModelError::DeadlineExceeded.into());
        }
        let observe = async {
            self.wait(self.overlay.hide_for_capture()).await?;
            self.wait(self.desktop.observe(request)).await
        };
        let result = match stop {
            Some(local) => tokio::select! {
                biased;
                _ = local.cancelled() => Err(ModelError::Cancelled.into()),
                frame = observe => frame,
            },
            None => observe.await,
        };
        // Local playback completion must drain restoration without cancelling the command.
        let restored = self.overlay.restore_after_capture().await;
        match result {
            Ok(observation) => {
                restored?;
                Ok(observation)
            }
            Err(ControlError::Model(ModelError::Cancelled))
                if stop.is_some_and(CancellationToken::is_cancelled)
                    && !self.ctx.cancellation_token.is_cancelled() =>
            {
                restored?;
                Err(ModelError::Cancelled.into())
            }
            Err(err) => Err(err),
        }
    }

    pub async fn release_all(&self) -> Result<(), ControlError> {
        let started = Instant::now();
        let result = self.desktop.release_all_inputs().await;
        telemetry::record_release(started.elapsed());
        Ok(result?)
    }

    pub async fn capture(&mut self, request: CaptureRequest) -> Result<Observation, ControlError> {
        let started = std::time::Instant::now();
        let observation = self.capture_raw(request.clone(), None).await?;
        crate::debug::capture(&observation, started.elapsed());
        self.capture_request = request;
        self.last = Some(observation.clone());
        Ok(observation)
    }

    pub async fn before(&mut self) -> Result<Observation, ControlError> {
        match &self.last {
            Some(value) => Ok(value.clone()),
            None => self.capture(self.capture_request.clone()).await,
        }
    }

    // A failed refresh after an input cannot leave its original frame current.
    pub async fn after(&mut self) -> Result<Observation, ResultMsg> {
        self.last = None;
        self.capture(self.capture_request.clone())
            .await
            .map_err(|err| ResultMsg::Failed(format!("Action executed. Capture failed: {err}")))
    }

    /// Allow one bounded settling interval only if the UI has not changed yet.
    pub(super) async fn after_settled(&mut self, ms: u64) -> Result<Observation, ResultMsg> {
        let prior = self.last.clone();
        let frame = self.after().await?;
        if ms > 0
            && prior
                .as_ref()
                .is_some_and(|o| o.active_window == frame.active_window && o.frame == frame.frame)
        {
            let start = Instant::now();
            tokio::select! {
                _ = self.ctx.cancellation_token.cancelled() => return Err(ResultMsg::Failed("Cancelled".into())),
                _ = tokio::time::sleep(Duration::from_millis(ms)) => {}
            }
            crate::debug::time("UI settling", start.elapsed());
            return self.after().await;
        }
        Ok(frame)
    }

    pub(super) async fn apply_now(
        &self,
        id: u64,
        primitive: Primitive,
    ) -> Result<Receipt, ControlError> {
        if self.ctx.cancellation_token.is_cancelled() {
            return Err(DesktopError::Cancelled.into());
        }
        crate::performance::dispatch();
        crate::debug::event("Input dispatch", "Desktop primitive");
        self.wait(
            self.desktop
                .apply(id, primitive, self.ctx.cancellation_token.clone()),
        )
        .await
    }

    pub async fn apply(&self, id: u64, primitive: Primitive) -> Result<Receipt, ControlError> {
        // Even a backend returning immediately must give pending takeover events
        // a chance to preempt the next primitive in a burst.
        tokio::task::yield_now().await;
        self.apply_now(id, primitive).await
    }

    async fn drive_fresh(
        &mut self,
        before: &mut Observation,
        goal: MotorGoal,
        reviewed: bool,
    ) -> Result<Result<Receipt, String>, ControlError> {
        if self.continuous
            && motion::needs_continuous_samples(&goal)
            && before.captured_at.elapsed() >= motion::FRAME_PERIOD
        {
            let fresh = self.capture(self.capture_request.clone()).await?;
            if reviewed && let Gate::Block(reason) = gate::recheck(before, &fresh) {
                return Ok(Err(reason));
            }
            *before = fresh;
        }
        let mut goal = goal;
        if self.desktop.capture_backend() == Some("Win32") {
            let request = goal;
            // Rebuild coordinates at most once, only for an unchanged window identity
            // and a geometry rejection before the driver dispatched any input.
            for attempt in 0..2 {
                let mut goal = request.clone();
                let (action, targets) = match &mut goal {
                    MotorGoal::Click { query, .. } => ("click", vec![query]),
                    MotorGoal::Locate { query } => ("inspect", vec![query]),
                    MotorGoal::Move { query } => ("hover", vec![query]),
                    MotorGoal::Drag { from, to } => ("drag", vec![from, to]),
                    MotorGoal::Scroll { target, .. } => ("scroll", vec![target]),
                };
                for target in targets {
                    self.overlay.activity("Finding control");
                    let result = match crate::resolver::describe(target, &self.original) {
                        Ok(description) => {
                            crate::resolver::resolve(
                                &self.ctx,
                                crate::resolver::TargetRequest {
                                    action,
                                    original: &self.original,
                                    target: description,
                                    observation: before,
                                },
                                |status| self.overlay.activity(status),
                            )
                            .await
                        }
                        Err(e) => Err(e),
                    };
                    let resolved = match result {
                        Ok(r) => r,
                        Err(e) => {
                            self.overlay.activity("Waiting for clarification");
                            crate::debug::event("Targeting", e.message());
                            return Ok(Err(format!("Resolution stopped. {}", e.message())));
                        }
                    };
                    let (x, y) = resolved.candidate.physical;
                    *target = Target::Point(NormPoint::from_pixel(resolved.bounds, x, y)?);
                }
                self.overlay.activity(if action == "click" {
                    "Clicking"
                } else {
                    "Checking focus"
                });
                match self.drive(before, goal).await {
                    Err(ControlError::Desktop(DesktopError::TargetRejected("window_moved")))
                        if attempt == 0 && !reviewed =>
                    {
                        let fresh = self.capture(self.capture_request.clone()).await?;
                        if !crate::resolver::validation::may_relocate(before, &fresh) {
                            return Ok(Err(
                                "Resolution stopped. Window or display identity changed.".into(),
                            ));
                        }
                        crate::debug::event(
                            "Recovery",
                            "Window moved before input. Resolving once on a fresh observation.",
                        );
                        *before = fresh;
                    }
                    result => return result.map(Ok),
                }
            }
            return Ok(Err("Resolution stopped. Window did not settle.".into()));
        }
        if let MotorGoal::Click { query, .. } = &mut goal
            && let Target::LabeledPoint {
                query: label,
                point,
            } = query
        {
            #[cfg(windows)]
            let native = if crate::performance::current().is_some_and(|p| p.automation) {
                let lookup = crate::desktop::win32::automation::lookup(
                    before,
                    label,
                    self.ctx.generation_id,
                    true,
                );
                Some(
                    self.wait(async { Ok::<_, ControlError>(lookup.await) })
                        .await?,
                )
            } else {
                None
            };
            #[cfg(not(windows))]
            let native = None;
            let resolved = match native {
                Some(location) => matching_center(before.bounds, *point, location),
                None if self.motor.is_direct() => Some(*point),
                None => None,
            };
            let Some(point) = resolved else {
                return Ok(Err("Cannot verify both click targets. Inspect the screen and send only query or point.".into()));
            };
            *query = Target::Point(point);
        }
        #[cfg(windows)]
        {
            if let MotorGoal::Click { query, .. }
            | MotorGoal::Move { query }
            | MotorGoal::Locate { query }
            | MotorGoal::Scroll { target: query, .. } = &mut goal
                && !crate::models::motor::is_explicit(query)
                && let Target::Query(label) = query
            {
                let generation = self.ctx.generation_id;
                let lookup = crate::desktop::win32::automation::locate(before, label, generation);
                let location = self
                    .wait(async { Ok::<_, ControlError>(lookup.await) })
                    .await?;
                if let Some((point, _)) = location {
                    *query = Target::Point(point);
                    crate::performance::count("Native target");
                } else {
                    crate::performance::count("Native lookup missed");
                }
            }
        }
        match self.drive(before, goal).await {
            Err(ControlError::Model(ModelError::Protocol(reason)))
                if !self.partial_motion
                    && reason == "Target not found"
                    && crate::performance::current().is_some() =>
            {
                self.overlay.activity("Refreshing screen");
                self.last = None;
                self.capture(self.capture_request.clone()).await?;
                Ok(Err("Target not found. Check the refreshed view or ask the user to identify the control.".into()))
            }
            Err(ControlError::Model(ModelError::Transport(_) | ModelError::Unavailable(_)))
                if !self.partial_motion && crate::performance::current().is_some() =>
            {
                // Replan only before any samples were dispatched. Even a failed
                // refresh must invalidate the target from the unavailable service.
                self.last = None;
                self.capture(self.capture_request.clone()).await?;
                crate::performance::count("Visual fallback");
                Ok(Err(
                    "Targeting service unavailable. Inspect the fresh screen and use a direct point only if unambiguous.".into(),
                ))
            }
            result => result.map(Ok),
        }
    }

    pub async fn execute(&mut self, update: Update) -> Result<ResultMsg, ControlError> {
        let inspect = matches!(&update, Update::Ready(Action::Inspect { .. }));
        let answer = telemetry::scope_motion(self.execute_inner(update)).await;
        let outcome = match &answer {
            Ok(ResultMsg::Verified(e)) => format!("{:?}", e.verdict),
            Ok(ResultMsg::Executed { .. }) if inspect => {
                "Inspection complete. No desktop input.".into()
            }
            Ok(ResultMsg::Executed { .. }) => "Dispatched, outcome unverified".into(),
            Ok(ResultMsg::Failed(reason)) => format!("Failed {reason}"),
            Err(ControlError::Desktop(DesktopError::PartialDispatch(_))) => {
                "partial_dispatch".into()
            }
            Err(_) => "Execution failed".into(),
            _ => "Rejected".into(),
        };
        crate::debug::event("Outcome", &outcome);
        answer
    }

    async fn execute_inner(&mut self, update: Update) -> Result<ResultMsg, ControlError> {
        if self.ctx.cancellation_token.is_cancelled() {
            return Err(ModelError::Cancelled.into());
        }
        if let Update::Ready(Action::Wait(delay)) = update {
            let started_at = Instant::now();
            let until = started_at
                .checked_add(delay)
                .ok_or_else(|| ControlError::InvalidRequest("Invalid wait".into()))?;
            tokio::select! {
                _ = self.ctx.cancellation_token.cancelled() => return Err(ModelError::Cancelled.into()),
                _ = tokio::time::sleep_until(until) => {}
            }
            let observation_id = self
                .last
                .as_ref()
                .map(|o| o.observation_id)
                .unwrap_or_default();
            return Ok(executed(
                Receipt {
                    observation_id,
                    started_at,
                    completed_at: Instant::now(),
                },
                None,
            ));
        }
        if matches!(update, Update::Ready(Action::Inspect { target: None })) {
            let started_at = Instant::now();
            let observation_id = self
                .capture(self.capture_request.clone())
                .await?
                .observation_id;
            return Ok(executed(
                Receipt {
                    observation_id,
                    started_at,
                    completed_at: Instant::now(),
                },
                None,
            ));
        }
        let mut before = self.before().await?;
        let id = before.observation_id;
        let started_at = Instant::now();
        let reviewed = matches!(
            gate::classify(&update, 0, Duration::ZERO),
            Gate::Review { .. }
        );
        #[cfg(windows)]
        let entry = match &update {
            Update::Ready(Action::Text(text)) => Some(text.as_str()),
            Update::SemanticAction { intent, target, .. }
                if intent.eq_ignore_ascii_case("clipboard_paste") =>
            {
                Some(target.as_str())
            }
            _ => None,
        };
        #[cfg(windows)]
        let literal = if crate::performance::current().is_some_and(|p| p.automation)
            && self.desktop.capture_backend() == Some("Win32")
            && let Some(text) = entry
        {
            self.overlay.activity("Waiting for focus");
            let check =
                crate::desktop::win32::automation::editor_focused(&before, self.ctx.generation_id);
            if !self
                .wait(async { Ok::<_, ControlError>(check.await) })
                .await?
            {
                self.overlay.activity("Waiting for clarification");
                return Ok(ResultMsg::Failed("Could not confirm an editable destination. No text sent. Ask the user to focus the editor.".into()));
            }
            let check = crate::desktop::win32::automation::contains_text(
                &before,
                self.ctx.generation_id,
                text,
            );
            let present = self
                .wait(async { Ok::<_, ControlError>(check.await) })
                .await?;
            Some((text.to_owned(), present))
        } else {
            None
        };
        let requested = if self.desktop.capture_backend() == Some("Win32") {
            match &update {
                Update::Ready(Action::Click { target, .. }) => {
                    crate::resolver::describe(target, &self.original).ok()
                }
                Update::Ready(Action::Key { chord })
                    if chord.join("+").eq_ignore_ascii_case("ctrl+t") =>
                {
                    Some(crate::resolver::Description {
                        label: "New tab".into(),
                        role: "button".into(),
                        expected_effect: "An additional browser tab opens".into(),
                        ..Default::default()
                    })
                }
                _ => None,
            }
        } else {
            None
        };
        let host_before = requested
            .as_ref()
            .filter(|d| d.label.eq_ignore_ascii_case("new tab") && d.role == "button")
            .and_then(|_| before.active_window.as_ref())
            .and_then(|window| self.desktop.browser_tabs(window));
        let mut predicate = None;
        let mut grounded = false;
        let mut effect = String::new();
        let receipt = match update {
            Update::SemanticAction {
                intent,
                target,
                expected_effect,
            } => {
                effect = expected_effect;
                match intent.to_ascii_lowercase().as_str() {
                    "clipboard_paste" => {
                        let primitive = if target.is_empty() {
                            let modifier = if cfg!(target_os = "macos") {
                                "Meta"
                            } else {
                                "Ctrl"
                            };
                            Primitive::Key {
                                chord: vec![modifier.into(), "v".into()],
                            }
                        } else {
                            Primitive::Text(target)
                        };
                        self.apply(id, primitive).await?
                    }
                    "focus_window" if native::focused(&before, &target) => {
                        return Ok(ResultMsg::Verified(Evidence {
                            observation_id: id,
                            verdict: Verdict::Confirmed {
                                reason: "Window already focused".into(),
                            },
                            elapsed: started_at.elapsed(),
                        }));
                    }
                    name @ ("open_url" | "launch_app" | "focus_window") => {
                        self.wait(native::launch(name, &target)).await?;
                        if name == "focus_window" {
                            predicate = Some(OsPredicate::WindowTitleContains(target));
                        }
                        Receipt {
                            observation_id: id,
                            started_at,
                            completed_at: Instant::now(),
                        }
                    }
                    name if name == "click" || gate::destructive(name) => {
                        let query = if target.trim().is_empty() {
                            intent
                        } else {
                            target
                        };
                        let goal = motion::goal(Action::Click {
                            target: Target::Query(query),
                            button: MouseButton::Left,
                            count: 1,
                        })?;
                        grounded = true;
                        match self.drive_fresh(&mut before, goal, reviewed).await? {
                            Ok(receipt) => receipt,
                            Err(reason) => return Ok(ResultMsg::Failed(reason)),
                        }
                    }
                    _ => return Ok(ResultMsg::Failed("Unsupported semantic action".into())),
                }
            }
            Update::Ready(Action::Key { chord }) => {
                if self.desktop.capture_backend() == Some("Win32")
                    && chord.join("+").eq_ignore_ascii_case("ctrl+t")
                {
                    let text = self.original.to_ascii_lowercase();
                    if text.split_whitespace().any(|word| word == "click")
                        || (host_before.is_none()
                            && !super::instant::is_browser(before.active_window.as_ref()))
                    {
                        return Ok(ResultMsg::Failed("Resolution stopped. Use the named New tab button for an explicit click or verify browser focus.".into()));
                    }
                }
                self.apply(id, Primitive::Key { chord }).await?
            }
            Update::Ready(Action::Text(text)) => self.apply(id, Primitive::Text(text)).await?,
            Update::Ready(action) => {
                effect = match &action {
                    Action::Click { .. } => "The requested target was clicked.",
                    Action::Drag { .. } => "The item moved to its destination.",
                    Action::Scroll { .. } => "The target scrolled.",
                    _ => "",
                }
                .into();
                grounded = true;
                match self
                    .drive_fresh(&mut before, motion::goal(action)?, reviewed)
                    .await?
                {
                    Ok(receipt) => receipt,
                    Err(reason) => return Ok(ResultMsg::Failed(reason)),
                }
            }
            _ => return Ok(ResultMsg::Failed("Unsupported action".into())),
        };
        #[cfg(windows)]
        if let Some((text, already_present)) = literal {
            self.overlay.activity("Verifying");
            let after = match self.after_settled(100).await {
                Ok(frame) => frame,
                Err(reason) => return Ok(reason),
            };
            let same_window = before.active_window.as_ref().map(|w| &w.id)
                == after.active_window.as_ref().map(|w| &w.id);
            let check = crate::desktop::win32::automation::contains_text(
                &after,
                self.ctx.generation_id,
                &text,
            );
            let verified = same_window
                && already_present == Some(false)
                && self
                    .wait(async { Ok::<_, ControlError>(check.await) })
                    .await?
                    == Some(true);
            let verdict = if verified {
                Verdict::Confirmed {
                    reason: "Requested text found in the focused editor after entry.".into(),
                }
            } else {
                Verdict::Uncertain{reason:"Input dispatched. Inspect the document for partial or existing text. Do not repeat it.".into()}
            };
            return Ok(ResultMsg::Verified(Evidence {
                observation_id: after.observation_id,
                verdict,
                elapsed: started_at.elapsed(),
            }));
        }
        if let Some(d) = &requested {
            effect = if d.expected_effect.trim().is_empty() {
                format!(
                    "The requested {} {} {} has activated. Require an observable state change.",
                    d.role, d.label, d.description
                )
            } else {
                d.expected_effect.clone()
            };
        }
        if effect.is_empty() {
            let grounding =
                grounded.then(|| receipt.started_at.saturating_duration_since(started_at));
            return Ok(executed(receipt, grounding));
        }
        let settle = if crate::performance::current().is_some()
            && (requested.is_some() || effect == "The requested target was clicked.")
        {
            150
        } else {
            0
        };
        self.overlay.activity("Verifying");
        let after = match self.after_settled(settle).await {
            Ok(frame) => frame,
            Err(failure) => return Ok(failure),
        };
        let observation_id = after.observation_id;
        let local = if let Some(previous) = host_before {
            let added = before.source == after.source
                && before.observation_id != after.observation_id
                && before
                    .active_window
                    .as_ref()
                    .zip(after.active_window.as_ref())
                    .is_some_and(|(old, new)| {
                        old.id == new.id
                            && old.app == new.app
                            && self
                                .desktop
                                .browser_tabs(new)
                                .is_some_and(|tabs| new_active_tab(&previous, &tabs))
                    });
            Some(if added {
                Verdict::Confirmed {
                    reason: "An additional tab is active in the same browser window.".into(),
                }
            } else {
                Verdict::Uncertain { reason: "Could not verify a new active tab in the original browser window. Do not repeat.".into() }
            })
        } else if let Some(d) = &requested {
            let result =
                crate::resolver::outcome::verify(&before, &after, d, self.ctx.generation_id);
            self.wait(async { Ok::<_, ControlError>(result.await) })
                .await?
        } else {
            None
        };
        let check = Check {
            before,
            after,
            expected_effect: effect,
            predicate,
            stop_condition: None,
        };
        crate::debug::time(
            "Input execution",
            receipt
                .completed_at
                .saturating_duration_since(receipt.started_at),
        );
        if grounded {
            crate::debug::time(
                "Target resolution",
                receipt.started_at.saturating_duration_since(started_at),
            );
        }
        let checking = std::time::Instant::now();
        let verdict = if let Some(verdict) = local {
            verdict
        } else if requested.as_ref().is_some_and(|d| d.role == "editor text") {
            // A screenshot cannot prove that a collapsed caret is on the
            // requested line. Keep subsequent keyboard commands gated.
            Verdict::Uncertain {
                    reason: "Could not verify the caret on the requested line. Do not edit or repeat the click.".into(),
                }
        } else {
            match self.wait(self.verify.assess(self.ctx.clone(), check)).await {
                Ok(v) => v,
                Err(ControlError::Model(ModelError::Unavailable(_) | ModelError::Transport(_)))
                    if requested.is_some() =>
                {
                    Verdict::Uncertain {
                        reason: "Verification service unavailable after input. Do not repeat."
                            .into(),
                    }
                }
                Err(e) => return Err(e),
            }
        };
        crate::debug::event("Verification", &format!("{verdict:?}"));
        crate::debug::time("Verifier only", checking.elapsed());
        crate::debug::action_complete();
        Ok(ResultMsg::Verified(Evidence {
            observation_id,
            verdict,
            elapsed: started_at.elapsed(),
        }))
    }
}

pub(super) fn executed(receipt: Receipt, grounding: Option<Duration>) -> ResultMsg {
    ResultMsg::Executed {
        timings: Timings {
            queued: Duration::ZERO,
            grounding,
            execution: receipt.completed_at.duration_since(receipt.started_at),
        },
        receipt,
    }
}
