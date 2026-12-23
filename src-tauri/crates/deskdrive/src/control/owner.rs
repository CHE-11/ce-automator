//! The only writer of session state. Slow work is polled alongside input and
//! HUD events. A second operation cannot start until the first one has drained.
use std::collections::VecDeque;
use std::sync::atomic::AtomicU64;

use futures::{StreamExt, future::BoxFuture, stream::BoxStream};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::desktop::{InputEvent, InputKind, InputSource};
use crate::models::{BrainEvent, BrainInput, Ctx, Output, SpeechEvent};
use crate::overlay::{HudContext, HudCue, HudCueKind, HudPhase, OverlayEvent, PillState, Scene};

use super::{work::Work, *};
use SessionState::*;

#[cfg(test)]
mod connectivity_tests;
mod dialogue;
mod memory;
use dialogue::{BrainStep, Destination, Dialogue, Microphone};
mod feedback;
use feedback::ActionFeedback;
mod review;
use review::Pending;

const MAX_AUDIO_CHUNKS: usize = 512;
const MAX_AUDIO_SAMPLES: usize = 24_000 * 60;

type Job = BoxFuture<'static, (Work, Completion)>;

enum TurnWork {
    Dialogue(Result<BrainStep, String>),
    Playback(Result<(), AudioError>),
    Job(Box<Work>, Completion),
    Speech(Option<Result<SpeechEvent, ModelError>>),
}

async fn next_work(
    dialogue: &mut Option<Dialogue>,
    playback: &mut Option<BoxFuture<'static, Result<(), AudioError>>>,
    job: &mut Option<Job>,
    speech: &mut Option<Microphone>,
    has_pending: bool,
) -> TurnWork {
    let has_job = job.is_some();
    let busy = has_job || playback.is_some() || has_pending;
    let has_dialogue = dialogue.is_some();
    let speech_ready = speech.is_some() && !has_pending && (!has_job || has_dialogue);
    let local_interrupt = crate::performance::current().is_some_and(|p| p.interrupt);
    let audio_sink = dialogue
        .as_ref()
        .filter(|_| playback.is_some() && speech_ready && !local_interrupt)
        .map(|brain| brain.input.clone());
    let poll_dialogue = async {
        dialogue
            .as_mut()
            .unwrap()
            .next_event(has_job, has_pending, busy)
            .await
    };
    let poll_speech = async {
        if let Some(input) = audio_sink {
            // We are the only producer. Wait for space for this PCM
            // chunk plus the outstanding tool result and its frame, but do not
            // let a closed brain channel impersonate microphone EOF.
            let _ = input.reserve_many(3).await;
        }
        speech.as_mut().unwrap().events.next().await
    };
    if busy && local_interrupt {
        tokio::select! {
            biased;
            event = poll_speech, if speech_ready => TurnWork::Speech(event),
            event = poll_dialogue, if has_dialogue => TurnWork::Dialogue(event),
            result = async { playback.as_mut().unwrap().await }, if playback.is_some() => TurnWork::Playback(result),
            (work, completion) = async { job.as_mut().unwrap().await }, if job.is_some() => TurnWork::Job(Box::new(work), completion),
        }
    } else if busy {
        tokio::select! {
            biased;
            // Urgent withdrawals and errors must preempt busy work.
            event = poll_dialogue, if has_dialogue => TurnWork::Dialogue(event),
            result = async { playback.as_mut().unwrap().await }, if playback.is_some() => {
                TurnWork::Playback(result)
            }
            (work, completion) = async { job.as_mut().unwrap().await }, if job.is_some() => {
                TurnWork::Job(Box::new(work), completion)
            }
            event = poll_speech, if speech_ready => TurnWork::Speech(event),
        }
    } else {
        tokio::select! {
            biased;
            // While idle, queued user speech wins over an ordinary Brain completion.
            event = poll_speech, if speech_ready => TurnWork::Speech(event),
            event = poll_dialogue, if has_dialogue => TurnWork::Dialogue(event),
        }
    }
}

enum Completion {
    Refresh(Result<Observation, ControlError>),
    Prompt(Option<Reply<()>>, Result<BrainInput, ControlError>),
    Proposed(Destination, Result<(), ControlError>),
    Rechecked(Destination, Result<Gate, ControlError>),
    Submitted(Destination, Result<ResultMsg, ControlError>),
    Observed(Reply<Observation>, Result<Observation, ControlError>),
    Annotated(
        Destination,
        Result<Vec<OverlayShape>, ControlError>,
        Option<ResultMsg>,
    ),
}

pub(super) struct Owner {
    memory: memory::ConversationMemory,
    offline: bool,
    #[cfg(windows)]
    settings_open: Option<bool>,
    status: ControlStatus,
    events: broadcast::Sender<SessionEvent>,
    job: Option<Job>,
    last: Option<Observation>,
    capture_request: CaptureRequest,
    token: CancellationToken,
    config: ControlConfig,
    desktop: Arc<dyn DesktopBackend>,
    overlay: Arc<dyn Overlay>,
    audio: Option<Arc<dyn AudioBackend>>,
    models: ModelBundle,
    shapes: Vec<OverlayShape>,
    last_escape: Option<Instant>,
    takeover_until: Option<Instant>,
    repeats: gate::RepeatGuard,
    pending: Option<Pending>,
    active_command: Option<String>,
    hud_command: Option<Arc<str>>,
    hud_seq: Arc<AtomicU64>,
    has_partial: bool,
    review_observation: Option<u64>,
    instant_turn: bool,
    audio_queue: VecDeque<Vec<i16>>,
    dialogue: Option<Dialogue>,
    replacement: Option<crate::models::LiveCheckpoint>,
    speech: Option<Microphone>,
    resume_prompt: Option<Arc<str>>,
    mute: bool,
    playback: Option<BoxFuture<'static, Result<(), AudioError>>>,
}

impl Owner {
    pub(super) fn new(
        config: ControlConfig,
        desktop: Arc<dyn DesktopBackend>,
        overlay: Arc<dyn Overlay>,
        audio: Option<Arc<dyn AudioBackend>>,
        models: ModelBundle,
    ) -> Self {
        Self {
            #[cfg(windows)]
            settings_open: None,
            memory: Default::default(),
            offline: false,
            events: broadcast::channel(256).0,
            status: ControlStatus {
                session_id: Uuid::new_v4().to_string(),
                generation_id: 1,
                scene_revision: 0,
                observation_id: None,
                next_seq: 1,
                state: Ready,
                review_id: None,
            },
            token: CancellationToken::new(),
            job: None,
            last: None,
            capture_request: config.capture.clone(),
            config,
            desktop,
            overlay,
            audio,
            models,
            shapes: Vec::new(),
            last_escape: None,
            takeover_until: None,
            repeats: gate::RepeatGuard::default(),
            pending: None,
            active_command: None,
            hud_command: None,
            hud_seq: Arc::default(),
            has_partial: false,
            review_observation: None,
            instant_turn: false,
            audio_queue: VecDeque::new(),
            dialogue: None,
            replacement: None,
            speech: None,
            resume_prompt: None,
            mute: false,
            playback: None,
        }
    }

    fn needs_network_check(&self) -> bool {
        cfg!(windows) && self.models.capabilities.requires_internet
    }

    fn disconnected(&self) -> bool {
        #[cfg(windows)]
        if self.needs_network_check() {
            use windows_sys::Win32::{
                NetworkManagement::IpHelper::GetNetworkConnectivityHint, Networking::WinSock::*,
            };
            let mut hint = NL_NETWORK_CONNECTIVITY_HINT::default();
            // SAFETY: the output pointer is valid for this synchronous call.
            if unsafe { GetNetworkConnectivityHint(&mut hint) } != 0 {
                return self.offline;
            }
            let level = hint.ConnectivityLevel;
            return level == NetworkConnectivityLevelHintNone
                || level == NetworkConnectivityLevelHintLocalAccess
                || level == NetworkConnectivityLevelHintConstrainedInternetAccess
                || (self.offline && level != NetworkConnectivityLevelHintInternetAccess);
        }
        false
    }

    pub(super) fn initialize(&mut self) {
        self.start_with_connectivity(self.disconnected());
    }

    fn start_with_connectivity(&mut self, offline: bool) {
        self.offline = offline;
        if self.offline || self.config.start_paused {
            self.status.state = Paused;
        } else {
            self.listen();
        }
    }

    async fn connectivity_changed(&mut self, offline: bool) {
        if self.offline == offline {
            return;
        }
        self.offline = offline;
        if self.status.state == Terminated {
            return;
        }
        if offline {
            #[cfg(windows)]
            if let Some(paused) = &mut self.settings_open {
                *paused = true;
            }
            let _ = self.interrupt(Paused).await;
        } else {
            // Restore the Resume button without reopening the microphone.
            self.status.scene_revision += 1;
            let _ = self.present().await;
        }
    }

    pub(super) async fn run(
        mut self,
        mut controls: mpsc::Receiver<Control>,
        mut requests: mpsc::Receiver<Request>,
        inputs: BoxStream<'static, Result<InputEvent, DesktopError>>,
        hud: BoxStream<'static, Result<OverlayEvent, OverlayError>>,
    ) {
        let talk = self.config.push_to_talk.clone().unwrap_or_default();
        let mut keys = talk.subscribe();
        keys.mark_changed();
        let mut last_press = 0;
        let mut turn: Option<talk::Turn> = None;
        let mut inputs = inputs.fuse();
        let mut hud = hud.fuse();
        let mut state = self.status.state;
        let mut network = tokio::time::interval(Duration::from_secs(1));
        network.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            let draining_audio = self.finish_if_idle().await;
            let playing = matches!(self.status.state, Ready | Listening | Running | Reviewing);
            talk.playing(playing);
            if !playing {
                turn = None;
            }
            if state != self.status.state {
                state = self.status.state;
                if crate::debug::enabled() {
                    crate::debug::event("State", &format!("{state:?}"));
                }
                let _ = self.events.send(SessionEvent::State(state));
            }
            let deadline = self
                .pending
                .as_ref()
                .map(|review| review.prompt.deadline)
                .or_else(|| self.dialogue.as_ref().map(|brain| brain.deadline));
            let backlogged = self.dialogue.as_ref().and_then(Dialogue::backlogged);
            let has_pending = self.pending.is_some();
            let can_request = self.job.is_none();
            let has_work = self.dialogue.is_some()
                || self.job.is_some()
                || self.playback.is_some()
                || (self.speech.is_some() && !has_pending);
            tokio::select! {
                biased;
                _ = keys.changed() => {
                    let key = *keys.borrow_and_update();
                    if key.discard { turn = None; }
                    if key.id == last_press { continue; }
                    last_press = key.id;
                    turn = None;
                    if !playing || !key.playing { continue; }
                    self.resume_prompt = None;
                    if self.interrupt(Ready).await.is_err() || self.status.state != Ready {
                        talk.abort();
                        continue;
                    }
                    if key.down && !key.discard && self.models.capabilities.speech_input
                        && let Some(audio) = self.audio.clone() {
                        turn = Some(talk::record(audio, keys.clone(), key.id,
                            self.models.speech.clone(), self.models.capabilities.brain_audio_input,
                            self.context(self.token.child_token()), self.config.model_timeout));
                    }
                }
                _ = network.tick(), if self.needs_network_check() => {
                    self.connectivity_changed(self.disconnected()).await;
                }
                _ = async { tokio::time::sleep_until(deadline.unwrap()).await }, if deadline.is_some() => {
                    self.pause_with_error(if has_pending {
                        "Confirmation expired. The action was cancelled.".into()
                    } else {
                        ModelError::DeadlineExceeded.to_string()
                    }).await;
                }
                Some(input) = inputs.next() => match input {
                    Ok(event) => self.input(event).await,
                    Err(DesktopError::InputLagged) => self.pause_with_error(DesktopError::InputLagged).await,
                    Err(_) => { let _ = self.interrupt(Terminated).await; }
                },
                Some(event) = hud.next() => match event {
                    Ok(event) => self.overlay_event(event).await,
                    Err(_) => { let _ = self.interrupt(Terminated).await; }
                },
                control = controls.recv() => match control {
                    Some(control) => self.control(control).await,
                    None => break,
                },
                result = async { turn.as_mut().unwrap().await }, if turn.is_some() => {
                    turn = None;
                    if keys.has_changed().unwrap_or(true) { continue; }
                    match result {
                        Ok(Some(BrainInput::Text(text))) => {
                            self.speech_event(Some(Ok(SpeechEvent::Final(text)))).await;
                        }
                        Ok(Some(prompt)) => {
                            self.status.state = Running;
                            self.prepare_brain(prompt, None);
                        }
                        Ok(None) => {}
                        Err(error) => {
                            talk.abort();
                            self.report_error(error);
                        }
                    }
                }
                work = next_work(
                    &mut self.dialogue,
                    &mut self.playback,
                    &mut self.job,
                    &mut self.speech,
                    has_pending,
                ), if has_work => match work {
                    TurnWork::Dialogue(event) => self.brain_event(event).await,
                    TurnWork::Playback(result) => {
                        self.playback = None;
                        if let Err(error) = result {
                            self.pause_with_error(error).await;
                        } else {
                            self.start_playback();
                        }
                    }
                    TurnWork::Job(work, completion) => {
                        let work = *work;
                        self.job = None;
                        self.active_command = None;
                        if work.partial_motion && crate::performance::current().is_some() {
                            // The controller may already have pressed or moved. Retire the
                            // entire turn before returning any failure to a waiting caller.
                            crate::performance::count("Motion aborted");
                            self.pause_with_error("Motion stopped before completion. Check the desktop before resuming.").await;
                            if let Completion::Submitted(reply, result) = completion {
                                self.respond(reply, result);
                            }
                            continue;
                        }
                        self.review_observation = match completion {
                            Completion::Rechecked(..) => self.status.observation_id,
                            _ => None,
                        };
                        self.last = work.last;
                        self.capture_request = work.capture_request;
                        self.status.observation_id = self.last.as_ref().map(|o| o.observation_id);
                        match (work.marker, completion) {
                            (Some(marker), Completion::Submitted(reply, Ok(receipt))) => {
                                self.annotate(reply, vec![marker], Some(receipt));
                            }
                            (_, completion) => self.complete(completion).await,
                        }
                    }
                    TurnWork::Speech(speech) => self.speech_event(speech).await,
                },
                permit = async { backlogged.as_ref().unwrap().reserve().await }, if backlogged.is_some() => {
                    // Release the reservation before the sole producer drains feedback first.
                    drop(permit);
                    self.dialogue.as_mut().unwrap().flush_input();
                }
                request = requests.recv(), if can_request => match request {
                    Some(Request::Submit(queued_at, envelope, update, reply)) => {
                        let reply = Destination { queued: queued_at.elapsed(), ..reply.into() };
                        self.submit(envelope, update, reply).await;
                    }
                    Some(Request::Observe(request, reply)) => {
                        if blocked(self.status.state) {
                            let _ = reply.send(Err(ControlError::Blocked(self.status.state)));
                            continue;
                        }
                        let mut work = self.work();
                        self.job = Some(Box::pin(async move {
                            let result = work.capture(request).await;
                            (work, Completion::Observed(reply, result))
                        }));
                    }
                    None => break,
                },
                _ = tokio::time::sleep(Duration::from_millis(50)), if draining_audio => {}
            }
        }
        let _ = self.interrupt(Terminated).await;
    }

    async fn control(&mut self, control: Control) {
        match control {
            #[cfg(windows)]
            Control::OpenSettings(reply) => {
                let result = if self.settings_open.is_none()
                    && matches!(self.status.state, Ready | Listening | Paused)
                {
                    let paused = self.status.state == Paused;
                    self.interrupt(Paused).await.map(|()| {
                        self.settings_open = Some(paused);
                    })
                } else {
                    Err(ControlError::Blocked(self.status.state))
                };
                let _ = reply.send(result);
            }
            #[cfg(windows)]
            Control::CloseSettings(models, sound, reply) => {
                let result = self.close_settings(models, sound).await;
                let _ = reply.send(result);
            }
            Control::Confirm(id, reply) => self.confirm_review(id, reply.into()).await,
            Control::Cancel(id, reply) => {
                let _ = reply.send(self.cancel_review(id).await);
            }
            Control::Status(reply) => {
                let _ = reply.send(Ok(self.status.clone()));
            }
            Control::Subscribe(reply) => {
                let _ = reply.send(Ok(self.events.subscribe()));
            }
            Control::ClearConversation(reply) => {
                let result = self.interrupt(Paused).await;
                self.memory = Default::default();
                self.status.session_id = Uuid::new_v4().to_string();
                self.resume_prompt = None;
                let _ = self.events.send(SessionEvent::ConversationCleared);
                let _ = reply.send(result);
            }
            Control::Stop(reply) => {
                let _ = reply.send(self.interrupt(Terminated).await);
            }
            Control::BeginEdit(reply) => {
                let _ = reply.send(self.begin_edit().await);
            }
            Control::Resume(reply) => {
                let _ = reply.send(self.resume().await);
            }
            Control::Interrupt(envelope, update, reply) => {
                self.submit(envelope, update, reply.into()).await;
            }
            Control::Command(text, reply) => self.command(text, Some(reply)).await,
        }
    }

    async fn overlay_event(&mut self, event: OverlayEvent) {
        match event {
            OverlayEvent::PauseClicked => {
                if matches!(self.status.state, Ready | Listening | Running | Reviewing) {
                    let _ = self.interrupt(Paused).await;
                }
            }
            OverlayEvent::StopClicked => {
                let _ = self.interrupt(Terminated).await;
            }
            OverlayEvent::BeginEdit => {
                let _ = self.begin_edit().await;
            }
            OverlayEvent::CancelEdit => {
                if self.status.state == Editing {
                    let _ = self.interrupt(Paused).await;
                }
            }
            OverlayEvent::ResumeClicked => {
                if matches!(self.status.state, Paused | Editing) {
                    let _ = self.resume().await;
                }
            }
            OverlayEvent::ConfirmClicked(id) => {
                self.confirm_review(id, Destination::default()).await
            }
            OverlayEvent::CancelClicked(id) => {
                let _ = self.cancel_review(id).await;
            }
            OverlayEvent::SubmitCommand(text) => {
                if self.status.state == Editing {
                    self.command(text, None).await;
                }
            }
        }
    }

    async fn input(&mut self, event: InputEvent) {
        if event.source == InputSource::Synthetic {
            return;
        }
        // Physical events can queue while a local speech interruption drains.
        let running = self.status.state == Running
            || (self.status.state == Listening
                && self.takeover_until.is_some_and(|until| event.at <= until));
        let takeover = match event.kind {
            InputKind::Key { key, pressed: true }
                if key.eq_ignore_ascii_case("Escape") || key.eq_ignore_ascii_case("Esc") =>
            {
                if self
                    .last_escape
                    .replace(event.at)
                    .and_then(|last| event.at.checked_duration_since(last))
                    .is_some_and(|gap| gap <= self.config.double_escape_window)
                {
                    self.last_escape = None;
                    if !matches!(self.status.state, Paused | Terminated) {
                        let _ = self.interrupt(Paused).await;
                    }
                    return;
                }
                !self.config.explicit_pause_only && self.status.state == Reviewing
            }
            _ if self.config.explicit_pause_only => return,
            InputKind::Key { pressed, .. } => pressed,
            // While reviewing, the user owns the pointer and must reach the Pill.
            InputKind::Motion { dx, dy } => {
                // A zero deadband opts into takeover even between commands.
                let watching = running
                    || (self.config.deadband_px == 0.
                        && matches!(self.status.state, Ready | Listening));
                if watching && dx.hypot(dy) > self.config.deadband_px {
                    let _ = self.interrupt(Paused).await;
                }
                return;
            }
            InputKind::Button {
                pressed,
                on_overlay,
                ..
            } => pressed && !on_overlay,
            InputKind::Scroll { delta } => delta != 0,
        };
        if takeover && (running || self.status.state == Reviewing) {
            let _ = self.interrupt(Paused).await;
        }
    }

    #[cfg(windows)]
    async fn close_settings(
        &mut self,
        models: Option<Box<ModelBundle>>,
        sound: bool,
    ) -> Result<(), ControlError> {
        let Some(was_paused) = self.settings_open.take() else {
            return Err(ControlError::Blocked(self.status.state));
        };
        if self.status.state != Paused {
            return Err(ControlError::Blocked(self.status.state));
        }
        if let Some(models) = models {
            let caps = models.capabilities;
            // Keep the lazy HUD-selected backend across speech off/on changes.
            if !sound {
                self.audio = None;
            } else if self.audio.is_none() && (caps.speech_input || caps.brain_audio_output) {
                self.audio = Some(crate::audio::platform_audio()?);
            }
            self.memory = Default::default();
            self.models = *models;
        }
        self.offline = self.disconnected();
        if was_paused || self.offline {
            self.present().await?;
            Ok(())
        } else {
            self.resume().await
        }
    }

    async fn begin_edit(&mut self) -> Result<(), ControlError> {
        if self.offline {
            return Err(ControlError::Blocked(self.status.state));
        }
        #[cfg(windows)]
        if self.settings_open.is_some() {
            return Err(ControlError::Blocked(self.status.state));
        }
        if self.status.state == Terminated {
            return Err(ControlError::Blocked(Terminated));
        }
        self.interrupt(Editing).await
    }

    async fn resume(&mut self) -> Result<(), ControlError> {
        if self.offline {
            return Err(ControlError::Blocked(self.status.state));
        }
        #[cfg(windows)]
        if self.settings_open.is_some() {
            return Err(ControlError::Blocked(self.status.state));
        }
        if self.status.state == Reviewing {
            return Err(ControlError::Blocked(Reviewing));
        }
        if matches!(self.status.state, Terminated | Paused | Editing) {
            if self.disconnected() {
                self.connectivity_changed(true).await;
                return Err(ControlError::Blocked(self.status.state));
            }
            self.last_escape = None;
            self.status.state = Ready;
            self.listen();
            self.present().await?;
        }
        Ok(())
    }

    fn retire_generation(&mut self) {
        self.memory.finish(true);
        self.replacement = None;
        self.partial(String::new());
        self.repeats.reset();
        self.active_command = None;
        self.hud_command = None;
        self.review_observation = None;
        self.instant_turn = false;
        self.audio_queue.clear();
        self.takeover_until = None;
        self.token.cancel();
        self.dialogue = None;
        self.speech = None;
        self.playback = None;
        self.token = CancellationToken::new();
        self.status.generation_id += 1;
    }

    fn report_error(&self, error: impl std::fmt::Display) {
        crate::debug::event("Error", &error.to_string());
        let _ = self.events.send(SessionEvent::Error(error.to_string()));
    }

    async fn pause_with_error(&mut self, error: impl std::fmt::Display) {
        self.report_error(error);
        let _ = self.interrupt(Paused).await;
    }

    async fn interrupt(&mut self, state: SessionState) -> Result<(), ControlError> {
        if self.dialogue.is_some() {
            crate::debug::event("Interrupted", "Session interrupted");
        }
        let started = std::time::Instant::now();
        let active = self.job.is_some() || self.dialogue.is_some() || self.playback.is_some();
        if matches!(state, Paused | Terminated | Editing) {
            if let Some(talk) = &self.config.push_to_talk {
                talk.playing(false);
            }
            self.resume_prompt = None;
        }
        let leaving_running = self.status.state == Running && state == Listening;
        self.overlay.invalidate_feedback(self.status.generation_id);
        self.retire_generation();
        self.status.scene_revision += 1;
        if state == Terminated {
            self.memory = Default::default();
        }
        self.status.state = state;
        self.status.review_id = None;
        self.pending = None;
        self.status.observation_id = None;
        self.last = None;
        self.shapes.clear();
        // Poll cancellation while releasing. An in-flight apply may still hold
        // the backend lock that release_all_inputs needs. A hidden HUD also
        // needs its paired restore before we present the new state.
        let job = self.job.take();
        let (drained, released, flushed) = tokio::join!(
            async move {
                match job {
                    Some(job) => Some(job.await.1),
                    None => None,
                }
            },
            self.desktop.release_all_inputs(),
            async {
                if let Some(audio) = &self.audio {
                    audio.flush_playback().await?;
                    if active {
                        crate::debug::time("Playback flush", started.elapsed());
                    }
                }
                Ok::<_, AudioError>(())
            }
        );
        if let Some(completion) = drained {
            let interrupted = if blocked(state) {
                ControlError::Blocked(state)
            } else {
                ModelError::Cancelled.into()
            };
            match completion {
                Completion::Proposed(reply, _)
                | Completion::Rechecked(reply, _)
                | Completion::Submitted(reply, _)
                | Completion::Annotated(reply, _, _) => {
                    self.respond(reply, Err(interrupted));
                }
                Completion::Prompt(reply, _) => {
                    if let Some(reply) = reply {
                        let _ = reply.send(Err(interrupted));
                    }
                }
                Completion::Refresh(_) => {}
                Completion::Observed(reply, _) => {
                    let _ = reply.send(Err(interrupted));
                }
            }
        }
        if let Err(error) = &released {
            self.report_error(error);
        }
        if let Err(error) = &flushed {
            self.report_error(error);
        }
        if (released.is_err() || flushed.is_err()) && state != Terminated {
            self.status.state = Paused;
        }
        // A replacement command draws Running in its cancellable capture job.
        if self.status.state != Running {
            self.present()
                .await
                .inspect_err(|error| self.report_error(error))?;
        }
        if leaving_running {
            self.takeover_until = Some(Instant::now());
        }
        released?;
        flushed?;
        if active {
            crate::performance::cancellation();
            crate::debug::time("Cancellation", started.elapsed());
        }
        Ok(())
    }

    pub(super) fn present(&self) -> BoxFuture<'_, Result<(), OverlayError>> {
        self.overlay.present_hud(self.scene(), self.hud_context())
    }

    fn hud_context(&self) -> HudContext {
        HudContext {
            generation_id: self.status.generation_id,
            command: self.hud_command.clone(),
            review_target: None,
        }
    }

    fn scene(&self) -> Scene {
        let pill = match self.status.state {
            Ready => PillState::Ready,
            Listening => PillState::Listening,
            Running => PillState::Running,
            Paused if self.offline => PillState::Offline,
            Paused => PillState::Paused,
            Editing => PillState::Editing,
            Reviewing => PillState::Reviewing(self.pending.as_ref().unwrap().prompt.clone()),
            Terminated => PillState::Terminated,
        };
        // The reference rectangle is only used by canvas shapes after a capture.
        let bounds = self.last.as_ref().map(|o| o.bounds).unwrap_or(Rect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        });
        Scene {
            revision: self.status.scene_revision,
            bounds,
            shapes: self.shapes.clone(),
            pill,
        }
    }

    async fn complete(&mut self, completion: Completion) {
        match completion {
            Completion::Prompt(reply, result) => {
                if let Ok(BrainInput::Text(text)) = &result {
                    let caps = self.desktop.capabilities();
                    let active = self.last.as_ref().and_then(|o| o.active_window.as_ref());
                    if let Some(point) = self
                        .last
                        .as_ref()
                        .and_then(|o| crate::resolver::user_click(text, o.bounds))
                    {
                        self.submit_instant(
                            Update::Ready(Action::Click {
                                target: Target::Point(point),
                                button: MouseButton::Left,
                                count: 1,
                            }),
                            reply,
                        )
                        .await;
                        return;
                    }
                    if text == "click here"
                        && crate::performance::current().is_some_and(|p| p.commands)
                    {
                        if let Some(pointer) = self
                            .last
                            .as_ref()
                            .and_then(|o| o.pointer.as_ref())
                            .filter(|p| !p.left && !p.right)
                        {
                            let point = pointer.point;
                            self.submit_instant(
                                Update::Ready(Action::Click {
                                    target: Target::Point(point),
                                    button: MouseButton::Left,
                                    count: 1,
                                }),
                                reply,
                            )
                            .await;
                        } else {
                            self.pause_with_error("No available pointer on this screen")
                                .await;
                        }
                        return;
                    }
                    if caps.capture
                        && caps.input_injection
                        && let Some(update) = instant::parse_browser(text, active).or_else(|| {
                            let shortcut = instant::browser_shortcut(text)?;
                            self.desktop.browser_tabs(active?)?;
                            Some(shortcut)
                        })
                    {
                        self.submit_instant(update, reply).await;
                        return;
                    }
                }
                if let Err(error) = &result {
                    self.pause_with_error(error).await;
                }
                let result = result.map(|input| self.open_brain(input));
                if let Some(reply) = reply {
                    let _ = reply.send(result);
                }
            }
            Completion::Proposed(reply, result) => {
                if let Err(error) = &result {
                    self.pause_with_error(error).await;
                }
                self.respond(
                    reply,
                    result.map(|()| self.nack("Awaiting confirmation on the desktop")),
                );
            }
            Completion::Rechecked(reply, result) => {
                if let Err(error) = &result {
                    self.report_error(error);
                }
                self.rechecked(reply, result).await;
            }
            Completion::Submitted(reply, result) => {
                if result.is_err() {
                    let _ = self.desktop.release_all_inputs().await;
                }
                let result = match result {
                    Err(ControlError::Desktop(DesktopError::StaleObservation(_))) => {
                        Ok(self.nack("Stale observation"))
                    }
                    result => result,
                };
                self.respond(reply, result);
            }
            Completion::Refresh(result) => {
                if let (Ok(observation), Some(brain)) = (result, &mut self.dialogue) {
                    brain.observe(observation, self.status.scene_revision);
                }
            }
            Completion::Observed(reply, result) => {
                let _ = reply.send(result);
            }
            Completion::Annotated(reply, result, receipt) => {
                let result = result.map(|shapes| {
                    self.shapes = shapes;
                    self.status.scene_revision += 1;
                    receipt.unwrap_or_else(|| self.ack())
                });
                self.respond(reply, result);
            }
        }
    }

    fn context(&self, cancellation_token: CancellationToken) -> Ctx {
        Ctx {
            session_id: self.status.session_id.clone(),
            generation_id: self.status.generation_id,
            deadline: Instant::now() + self.config.model_timeout,
            cancellation_token,
        }
    }

    fn work(&self) -> Work {
        Work {
            original: self.hud_command.clone().unwrap_or_default(),
            ctx: self.context(self.token.child_token()),
            verify: self.models.verify.clone(),
            motor: self.models.motor.clone(),
            continuous: self.models.capabilities.continuous_motor,
            partial_motion: false,
            marker: None,
            desktop: self.desktop.clone(),
            overlay: self.overlay.clone(),
            capture_request: self.capture_request.clone(),
            last: self.last.clone(),
        }
    }

    fn ack(&self) -> ResultMsg {
        let now = Instant::now();
        work::executed(
            Receipt {
                observation_id: self.status.observation_id.unwrap_or_default(),
                started_at: now,
                completed_at: now,
            },
            None,
        )
    }

    fn nack(&self, reason: &str) -> ResultMsg {
        ResultMsg::Nack {
            reason: reason.into(),
            current_generation: self.status.generation_id,
            current_revision: self.status.scene_revision,
        }
    }

    fn reject(
        &self,
        envelope: &Envelope,
        update: &Update,
    ) -> Option<Result<ResultMsg, ControlError>> {
        let status = &self.status;
        if envelope.session_id != status.session_id
            || envelope.generation_id != status.generation_id
        {
            return Some(Ok(self.nack("Stale session or generation")));
        }
        if envelope.scene_revision != status.scene_revision
            || matches!(update, Update::SceneDelta { base_revision, .. } if *base_revision != status.scene_revision)
        {
            return Some(Ok(self.nack("Stale scene revision")));
        }
        // Confirmation captures a fresh frame. The tool can still be cancelled
        // against its original frame, but no other action gets this exception.
        let cancels_reviewed = matches!(update, Update::Cancelled(_))
            && self.active_command.as_ref() == Some(&envelope.command_id)
            && envelope.observation_id == self.review_observation;
        if envelope.observation_id.is_some()
            && envelope.observation_id != status.observation_id
            && !cancels_reviewed
        {
            return Some(Ok(self.nack("Stale observation")));
        }
        if blocked(status.state) && !matches!(update, Update::Ready(Action::Stop)) {
            return Some(Err(ControlError::Blocked(status.state)));
        }
        None
    }

    fn input_error(&self, update: &Update) -> Option<ControlError> {
        (!self.desktop.capabilities().input_injection && gate::acts_on_desktop(update)).then(|| {
            DesktopError::Unavailable(
                "Input control is not available on this desktop. It can be observed only".into(),
            )
            .into()
        })
    }

    async fn submit(&mut self, envelope: Envelope, update: Update, mut reply: Destination) {
        reply.inspect = matches!(&update, Update::Ready(Action::Inspect { .. }));
        if reply.command_id.is_some()
            && crate::performance::current().is_some()
            && let Err(reason) = self.memory.request(
                &update,
                self.last.as_ref().and_then(|o| o.active_window.as_ref()),
            )
        {
            self.memory.needs_clarification();
            self.overlay.activity("Waiting for clarification");
            self.respond(reply, Ok(ResultMsg::Failed(reason.into())));
            return;
        }
        if let Some(rejected) = self.reject(&envelope, &update) {
            self.respond(reply, rejected);
            return;
        }
        if !self.desktop.capabilities().capture
            && !matches!(update, Update::Ready(Action::Stop) | Update::Cancelled(_))
        {
            self.respond(
                reply,
                Err(DesktopError::Unavailable("No display connected".into()).into()),
            );
            return;
        }
        // A capture-only desktop can be watched but not driven. This runs before
        // anything is proposed for review or handed to a motor or the launcher,
        // so no route to the desktop is left open, semantic actions included.
        if let Some(error) = self.input_error(&update) {
            self.respond(reply, Err(error));
            return;
        }
        self.status.next_seq += 1;
        if matches!(update, Update::Ready(Action::Stop) | Update::Cancelled(_)) {
            let state = if matches!(update, Update::Cancelled(_)) {
                Paused
            } else {
                Terminated
            };
            let result = self.interrupt(state).await.map(|_| self.ack());
            self.respond(reply, result);
            return;
        }
        let gate = if self.instant_turn && matches!(update, Update::Ready(Action::Click { .. })) {
            Gate::Review {
                review_id: self.status.next_seq - 1,
                deadline: Instant::now() + self.config.review_timeout,
            }
        } else {
            gate::classify(
                &update,
                self.status.next_seq - 1,
                self.config.review_timeout,
            )
        };
        if let Gate::Block(reason) = gate {
            self.respond(reply, Ok(ResultMsg::Failed(reason)));
            return;
        }
        if reply.command_id.is_some()
            && gate::acts_on_desktop(&update)
            && self.repeats.blocks(&update)
        {
            crate::performance::count("Repeated action blocked");
            self.respond(
                reply,
                Ok(self.nack(
                    "Repeated identical desktop action blocked. Inspect the screen or try a different approach.",
                )),
            );
            return;
        }
        if let Gate::Review {
            deadline,
            review_id,
        } = gate
        {
            self.propose(update, reply, review_id, deadline);
            return;
        }
        self.execute(update, reply);
    }

    fn execute(&mut self, update: Update, reply: Destination) {
        let entering = self.status.state != Running;
        self.status.state = Running;
        if let Some(changes) = canvas::changes(&update) {
            self.annotate(reply, changes, None);
            return;
        }
        let mut work = self.work();
        let instant = self.instant_turn;
        let sequencing = self
            .dialogue
            .as_ref()
            .and_then(|brain| brain.sequence.as_ref())
            .is_some_and(|q| reply.command_id.as_ref() == Some(&q.active));
        let pacing = crate::performance::current().map_or(0, |p| p.pace_ms.min(500));
        let paced = reply.command_id.is_some() && gate::acts_on_desktop(&update) && pacing > 0;
        let presentation = (entering || instant).then(|| (self.scene(), self.hud_context()));
        let cues = self.feedback();
        let fragment = matches!(update, Update::Begin(_) | Update::Delta(_));
        let ack = self.ack();
        self.active_command = reply.command_id.clone();
        self.job = Some(Box::pin(async move {
            let result = async {
                if let Some((scene, context)) = presentation {
                    work.wait(work.overlay.present_hud(scene, context)).await?;
                }
                if fragment {
                    return Ok(ack);
                }
                if paced {
                    work.wait(async {
                        tokio::time::sleep(Duration::from_millis(u64::from(pacing))).await;
                        Ok::<_, ControlError>(())
                    })
                    .await?;
                }
                let interactive =
                    reply.command_id.is_some() && crate::performance::current().is_some();
                let stale = interactive
                    && gate::acts_on_desktop(&update)
                    && work
                        .last
                        .as_ref()
                        .is_some_and(|o| o.captured_at.elapsed() >= Duration::from_millis(1500));
                if sequencing || stale {
                    let baseline = work.before().await?;
                    let latest = work.capture(work.capture_request.clone()).await?;
                    let check = match &update {
                        Update::Ready(Action::Click {
                            target: Target::Query(_) | Target::Semantic(_),
                            ..
                        }) if work.desktop.capture_backend() == Some("Win32")
                            && !sequencing
                            && (gate::same_context(&baseline, &latest)
                                || crate::resolver::validation::may_relocate(
                                    &baseline, &latest,
                                ))
                            && !matches!(
                                gate::classify(&update, 0, Duration::ZERO),
                                Gate::Review { .. }
                            ) =>
                        {
                            Gate::Allow
                        }
                        Update::Ready(Action::Click {
                            target: Target::Point(point),
                            count: 1,
                            ..
                        }) if !sequencing
                            && !instant
                            && crate::performance::current().is_some_and(|p| p.validate_clicks) =>
                        {
                            gate::recheck_click(&baseline, &latest, *point)
                        }
                        _ => gate::recheck(&baseline, &latest),
                    };
                    if let Gate::Block(reason) = check {
                        crate::debug::event("Targeting", &reason);
                        return Ok(ResultMsg::Failed(reason));
                    }
                }
                ActionFeedback::attach(&mut work, cues.clone());
                if instant {
                    let result = instant::execute(&mut work, update).await?;
                    // The foreground and scroll position may have changed.
                    work.last = None;
                    return Ok(result);
                }
                let feedback = reply.command_id.is_some()
                    && !matches!(update, Update::Ready(Action::Inspect { .. }));
                let typing = matches!(&update, Update::Ready(Action::Text(_)));
                let result = match work.execute(update).await {
                    Err(ControlError::Desktop(DesktopError::TargetRejected(reason))) => {
                        work.last = None;
                        return Ok(ResultMsg::Failed(format!(
                            "Resolution stopped. {reason}. No input sent."
                        )));
                    }
                    Err(ControlError::Desktop(DesktopError::PartialDispatch(reason))) => {
                        work.last = None;
                        return Ok(ResultMsg::Failed(format!(
                            "partial_dispatch. {reason}. Do not repeat input."
                        )));
                    }
                    Err(ControlError::Desktop(DesktopError::StaleObservation(_)))
                        if interactive =>
                    {
                        work.last = None;
                        work.capture(work.capture_request.clone()).await?;
                        return Ok(ResultMsg::Failed(
                            "Focus or screen changed. Inspect before replanning.".into(),
                        ));
                    }
                    other => other?,
                };
                // Verification already supplies the post-action observation.
                // Never label the pre-action frame as the Brain's next view.
                if feedback
                    && matches!(result, ResultMsg::Executed { .. })
                    && let Err(failure) = work
                        .after_settled(if interactive && typing { 100 } else { 0 })
                        .await
                {
                    return Ok(failure);
                }
                Ok(result)
            }
            .await;
            if !fragment {
                cues.send(HudCueKind::ActionFinished);
            }
            (work, Completion::Submitted(reply, result))
        }));
    }

    fn annotate(
        &mut self,
        reply: Destination,
        changes: Vec<OverlayShape>,
        receipt: Option<ResultMsg>,
    ) {
        if !changes.iter().all(canvas::valid) {
            self.respond(
                reply,
                Err(ControlError::InvalidRequest("Invalid canvas shape".into())),
            );
            return;
        }
        let mut scene = self.scene();
        let context = self.hud_context();
        scene.revision += 1;
        if changes.is_empty() {
            scene.shapes.clear();
        }
        scene.shapes.extend(changes);
        let mut work = self.work();
        self.active_command = reply.command_id.clone();
        self.job = Some(Box::pin(async move {
            let result = async {
                if !scene.shapes.is_empty() {
                    scene.bounds = work.before().await?.bounds;
                }
                work.wait(work.overlay.present_hud(scene.clone(), context))
                    .await?;
                Ok(scene.shapes)
            }
            .await;
            (work, Completion::Annotated(reply, result, receipt))
        }));
    }
}
