//! One in-flight operation. Only the owner polls this future, so cancellation
//! never leaves a detached task able to inject input into a later generation.
use std::future::Future;
use tokio_util::sync::CancellationToken;

use crate::{
    desktop::Primitive,
    models::{Check, Ctx, Motor, MotorGoal, OsPredicate, Verify, motor::telemetry},
};

use super::*;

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
        telemetry::scope_motion(self.execute_inner(update)).await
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
        if effect.is_empty() {
            let grounding =
                grounded.then(|| receipt.started_at.saturating_duration_since(started_at));
            return Ok(executed(receipt, grounding));
        }
        let settle = if crate::performance::current().is_some()
            && effect == "The requested target was clicked."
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
        let verdict = self
            .wait(self.verify.assess(self.ctx.clone(), check))
            .await?;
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
