//! Gemini Live uses one duplex socket per open stream. Capture and playback
//! are mono signed little-endian PCM at 16 kHz and 24 kHz respectively.
use std::{
    collections::{HashMap, HashSet, VecDeque},
    time::Duration,
};

use base64::{Engine, engine::general_purpose::STANDARD};
use futures::{FutureExt, StreamExt, future::BoxFuture, stream::FuturesUnordered};
use serde_json::{Value, json};
use tokio::time::Instant;
use url::Url;

use super::{
    Brain, BrainEvent, BrainInput, Ctx, Input, ModelError, Output, ProfileConfig,
    echo::EchoGate,
    media, tools,
    transport::{Events, Socket, Transport, invalid_response, output, receive, send},
};
use crate::{
    control::{ResultMsg, Update},
    models::{LiveCheckpoint, Pcm, Speech, SpeechEvent},
};

const API_PATH: &str =
    "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";
const MALFORMED_CALL_LIMIT: usize = 3;
const MAX_COALESCED_OBSERVATIONS: usize = 64;
type EncodedFrame = (u64, u64, Result<String, ModelError>);

impl Update {
    pub(crate) const LIVE_TOOL_CANCELLED: &str = "Tool call cancelled";
}

#[derive(Clone)]
pub(in crate::models) struct Live {
    motor: super::MotorMode,
    transport: Transport,
    model: String,
}

enum Destination {
    Brain(Events<BrainEvent>),
    Speech(Events<SpeechEvent>),
}

impl Live {
    pub fn new(profile: &ProfileConfig, key: Option<&str>) -> Result<Self, ModelError> {
        Self::with_motor(profile, key, super::MotorMode::Unspecified)
    }

    pub(super) fn with_motor(
        profile: &ProfileConfig,
        key: Option<&str>,
        motor: super::MotorMode,
    ) -> Result<Self, ModelError> {
        let base = profile.endpoint_url()?;
        let mut url =
            Url::parse(base).map_err(|_| ModelError::Config("Invalid Gemini endpoint".into()))?;
        if url.path() == "/" {
            url.set_path(API_PATH);
        }
        let transport = Transport::new(url.as_str(), key, "x-goog-api-key")?;
        if !transport.websocket() {
            return Err(ModelError::Config(
                "Gemini Live requires a WebSocket endpoint".into(),
            ));
        }
        let model = profile.model.as_deref().unwrap_or("gemini-4-live");
        Ok(Self {
            motor,
            transport,
            model: format!("models/{}", model.trim_start_matches("models/")),
        })
    }

    async fn run(
        &self,
        ctx: Ctx,
        mut input: Input<BrainInput>,
        destination: Destination,
        checkpoint: Option<LiveCheckpoint>,
    ) -> Result<(), ModelError> {
        let mut socket = self.transport.connect_with_retry("", true).await?;
        let mut setup = json!({
            "model":self.model, "generationConfig":{"responseModalities":["AUDIO"]},
            "inputAudioTranscription":{}, "outputAudioTranscription":{}
        });
        if matches!(destination, Destination::Brain(_)) {
            setup["tools"] = json!([{"functionDeclarations":tools::declarations(self.motor)}]);
        }
        if let Some(slot) = &checkpoint {
            setup["sessionResumption"] = match slot.0.lock().unwrap().take() {
                Some(handle) => json!({"handle":handle}),
                None => json!({}),
            };
        }
        send(&mut socket, json!({"setup":setup})).await?;
        let ack = receive(&mut socket).await?.ok_or_else(invalid_response)?;
        if ack.get("setupComplete").is_none() {
            return Err(ModelError::Protocol("Expected Gemini setupComplete".into()));
        }

        let mut session = Session {
            resumed: setup["sessionResumption"]["handle"].is_string(),
            checkpoint,
            ..Session::default()
        };
        let mut open = true;
        let mut ready_frame: Option<EncodedFrame> = None;
        let mut next_frame = Instant::now();
        loop {
            // A readable call still belongs to the last transmitted frame, and
            // an already-readable cancellation must settle before a queued local
            // tool response consumes its pending ID. Service one incoming item,
            // forward non-tool input so Audio/EOF cannot starve, and yield.
            while ready_frame.is_some() || !session.deferred_tools.is_empty() {
                if let Some(incoming) =
                    tokio::task::unconstrained(receive(&mut socket)).now_or_never()
                {
                    let Some(invalidated) = session
                        .handle_incoming(&ctx, &destination, &mut socket, incoming?)
                        .await?
                    else {
                        return Ok(());
                    };
                    if invalidated {
                        ready_frame = None;
                    }
                    if open
                        && let Some(item) = tokio::task::unconstrained(input.next()).now_or_never()
                    {
                        let eligible = ready_frame.is_none() && Instant::now() >= next_frame;
                        session
                            .handle_input(
                                &mut input,
                                &mut socket,
                                &mut open,
                                next_frame,
                                item,
                                eligible,
                            )
                            .await?;
                    }
                    tokio::task::consume_budget().await;
                    continue;
                }
                while let Some((command_id, result)) = session.deferred_tools.pop_front() {
                    session
                        .send_input(&mut socket, BrainInput::ToolResult { command_id, result })
                        .await?;
                }
                if let Some((id, revision, result)) = ready_frame.take() {
                    let data = result?;
                    crate::debug::frame_sent(id);
                    send(
                        &mut socket,
                        json!({"realtimeInput":{"video":{"mimeType":"image/jpeg","data":data}}}),
                    )
                    .await?;
                    next_frame = Instant::now() + Duration::from_secs(1);
                    session.scene.observation_id = Some(id);
                    session.scene.revision = revision;
                    session.awaiting_turn = true;
                }
                break;
            }

            if open
                && session.encoding.is_empty()
                && ready_frame.is_none()
                && Instant::now() >= next_frame
                && session.latest.is_some()
            {
                session
                    .drain_and_admit(&mut input, &mut socket, &mut open, next_frame, false)
                    .await?;
            }
            // An audio end can trigger the model's final reply. Let an admitted
            // screenshot or deferred tool response finish first, without
            // blocking reads or earlier PCM.
            if !open
                && session.encoding.is_empty()
                && ready_frame.is_none()
                && session.deferred_tools.is_empty()
            {
                if session.audio {
                    send(
                        &mut socket,
                        json!({"realtimeInput":{"audioStreamEnd":true}}),
                    )
                    .await?;
                    session.audio = false;
                }
                if !session.awaiting_turn {
                    let _ = socket.close(None).await;
                    return Ok(());
                }
            }
            tokio::task::consume_budget().await;
            tokio::select! {
                Some(frame) = session.encoding.next(), if !session.encoding.is_empty() => {
                    ready_frame = Some(frame);
                }
                incoming = receive(&mut socket) => {
                    match session.handle_incoming(&ctx, &destination, &mut socket, incoming?).await? {
                        None => return Ok(()),
                        Some(true) => ready_frame = None,
                        Some(false) => {}
                    }
                }
                item = input.next(), if open => {
                    let eligible = ready_frame.is_none() && Instant::now() >= next_frame;
                    session
                        .handle_input(
                            &mut input,
                            &mut socket,
                            &mut open,
                            next_frame,
                            item,
                            eligible,
                        )
                        .await?;
                }
                _ = tokio::time::sleep_until(next_frame),
                    if open && session.encoding.is_empty() && ready_frame.is_none() && session.latest.is_some() => {}
            }
        }
    }
}

impl Brain for Live {
    fn open(&self, ctx: Ctx, input: Input<BrainInput>) -> Output<BrainEvent> {
        let client = self.clone();
        output(ctx.clone(), move |events| async move {
            client
                .run(ctx, input, Destination::Brain(events), None)
                .await
        })
    }

    fn open_live(
        &self,
        ctx: Ctx,
        input: Input<BrainInput>,
        checkpoint: LiveCheckpoint,
    ) -> Output<BrainEvent> {
        let client = self.clone();
        output(ctx.clone(), move |events| async move {
            client
                .run(ctx, input, Destination::Brain(events), Some(checkpoint))
                .await
        })
    }
}

impl Speech for Live {
    fn open(&self, ctx: Ctx, mut input: Input<Pcm>) -> Output<SpeechEvent> {
        let Some(prefs) = crate::performance::current().filter(|p| p.interrupt) else {
            return self.transcribe(ctx, input);
        };
        // A separate Gemini recognizer may be waiting for its handshake or
        // transcript while another model controls the desktop. Poll the mic
        // independently, keeping all audio ordered and bounded by backpressure.
        let (tx, mut rx) = tokio::sync::mpsc::channel(32);
        let pcm = futures::stream::poll_fn(move |cx| rx.poll_recv(cx)).boxed();
        let mut remote = self.transcribe(ctx.clone(), pcm);
        output(ctx, move |events| async move {
            let mut sender = Some(tx);
            let mut detector = crate::models::speech::vad::Detector::default();
            let mut announced = false;
            loop {
                tokio::select! {
                    packet = async {
                        let tx = sender.as_ref().unwrap();
                        // The socket may close with final transcripts still queued.
                        // Stop forwarding PCM but drain the provider stream below.
                        let permit = tx.reserve().await.ok()?;
                        input.next().await.map(|packet| {
                            let onset = detector.push(&packet, prefs);
                            permit.send(packet);
                            onset
                        })
                    }, if sender.is_some() => {
                        let Some(onset) = packet else {
                            sender = None;
                            continue;
                        };
                        if onset && !announced {
                            announced = true;
                            crate::debug::speech_start();
                            events.emit(SpeechEvent::SpeechStarted).await?;
                        }
                    }
                    next = remote.next() => {
                        let Some(event) = next.transpose()? else {
                            return Ok(());
                        };
                        match event {
                            SpeechEvent::SpeechStarted if announced => continue,
                            SpeechEvent::SpeechStarted => {
                                announced = true;
                                crate::debug::speech_start();
                            }
                            SpeechEvent::SpeechEnded => announced = false,
                            _ => {}
                        }
                        events.emit(event).await?;
                    }
                }
            }
        })
    }
}

impl Live {
    fn transcribe(&self, ctx: Ctx, input: Input<Pcm>) -> Output<SpeechEvent> {
        let client = self.clone();
        output(ctx.clone(), move |events| async move {
            client
                .run(
                    ctx,
                    input.map(BrainInput::Audio).boxed(),
                    Destination::Speech(events),
                    None,
                )
                .await
        })
    }
}

fn decode_audio(data: &Value) -> Result<Pcm, ModelError> {
    let mime = data["mimeType"].as_str().ok_or_else(invalid_response)?;
    if !matches!(mime, "audio/pcm;rate=24000" | "audio/pcm") {
        return Err(ModelError::Protocol("Expected 24 kHz PCM audio".into()));
    }
    let bytes = STANDARD
        .decode(data["data"].as_str().ok_or_else(invalid_response)?)
        .map_err(|_| invalid_response())?;
    if !bytes.len().is_multiple_of(2) {
        return Err(invalid_response());
    }
    Ok(bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|s| i16::from_le_bytes(*s))
        .collect())
}

#[derive(Default)]
struct Session {
    resumed: bool,
    heard_user: bool,
    checkpoint: Option<LiveCheckpoint>,
    previous: Option<crate::desktop::Observation>,
    encoder: std::sync::Arc<media::Encoder>,
    audio: bool,
    encoding: FuturesUnordered<BoxFuture<'static, EncodedFrame>>,
    awaiting_turn: bool,
    latest: Option<(crate::desktop::Observation, u64)>,
    deferred_tools: VecDeque<(String, ResultMsg)>,
    scene: tools::Scene,
    seq: u64,
    pending: HashMap<String, (String, tools::Scene)>,
    malformed_calls: usize,
    interrupted: bool,
    echo: EchoGate,
    speaking: bool,
    transcript: String,
}

impl Session {
    fn checkpoint_update(&self, update: &Value) {
        if let Some(slot) = &self.checkpoint {
            *slot.0.lock().unwrap() = update["newHandle"]
                .as_str()
                .filter(|h| update["resumable"] == true && !h.is_empty() && h.len() <= 16384)
                .map(str::to_owned);
        }
    }

    fn admit_latest(&mut self) {
        if let Some((observation, revision)) = self.latest.take() {
            if crate::performance::current().is_some_and(|p| p.reuse) {
                if self.scene.revision == revision
                    && self.scene.observation_id.is_some()
                    && self.pending.is_empty()
                    && self.deferred_tools.is_empty()
                    && let Some(old) = &self.previous
                    && std::sync::Arc::ptr_eq(&old.frame, &observation.frame)
                    && old.bounds == observation.bounds
                    && old.active_window == observation.active_window
                    && old.monitors == observation.monitors
                    && old.pointer == observation.pointer
                    && old.captured_at.elapsed() < Duration::from_secs(3)
                {
                    self.scene.observation_id = Some(observation.observation_id);
                    crate::performance::count("Live frame skipped");
                    return;
                }
                self.previous = Some(observation.clone());
            } else {
                self.previous = None;
            }
            let encoder = self.encoder.clone();
            self.encoding.push(
                async move {
                    (
                        observation.observation_id,
                        revision,
                        encoder.encode(observation.frame, 1024).await,
                    )
                }
                .boxed(),
            );
        }
    }

    async fn drain_and_admit(
        &mut self,
        input: &mut Input<BrainInput>,
        socket: &mut Socket,
        open: &mut bool,
        next_frame: Instant,
        initial_fresh: bool,
    ) -> Result<(), ModelError> {
        // The timer and queued input can become ready together. Preserve
        // FIFO order across audio and text while refreshing video and deferring
        // tool results until readable server cancellations have settled.
        let mut fresh = initial_fresh;
        loop {
            let mut drained = false;
            for _ in 0..MAX_COALESCED_OBSERVATIONS {
                match tokio::task::unconstrained(input.next()).now_or_never() {
                    None => {
                        drained = true;
                        break;
                    }
                    Some(None) => {
                        *open = false;
                        if !fresh {
                            self.latest = None;
                        }
                        drained = true;
                        break;
                    }
                    Some(Some(BrainInput::Observation {
                        observation,
                        scene_revision,
                    })) => {
                        fresh |= observation.captured_at >= next_frame;
                        self.latest = Some((observation, scene_revision));
                    }
                    Some(Some(BrainInput::ToolResult { command_id, result })) => {
                        self.deferred_tools.push_back((command_id, result));
                    }
                    Some(Some(other)) => self.send_input(socket, other).await?,
                }
            }
            if drained {
                self.admit_latest();
                return Ok(());
            }
            tokio::task::consume_budget().await;
        }
    }

    async fn handle_input(
        &mut self,
        input: &mut Input<BrainInput>,
        socket: &mut Socket,
        open: &mut bool,
        next_frame: Instant,
        item: Option<BrainInput>,
        eligible: bool,
    ) -> Result<(), ModelError> {
        match item {
            Some(BrainInput::Observation {
                observation,
                scene_revision,
            }) => {
                let had_cached = self.latest.is_some();
                let fresh = observation.captured_at >= next_frame;
                self.latest = Some((observation, scene_revision));
                if eligible && self.encoding.is_empty() {
                    if had_cached {
                        self.drain_and_admit(input, socket, open, next_frame, fresh)
                            .await?;
                    } else {
                        self.admit_latest();
                    }
                }
            }
            Some(BrainInput::ToolResult { command_id, result }) => {
                self.deferred_tools.push_back((command_id, result));
            }
            Some(other) => self.send_input(socket, other).await?,
            None => {
                self.latest = None;
                *open = false;
            }
        }
        Ok(())
    }

    async fn send_input(
        &mut self,
        socket: &mut Socket,
        item: BrainInput,
    ) -> Result<(), ModelError> {
        let value = match item {
            BrainInput::Observation { .. } => unreachable!("observations use the video encoder"),
            BrainInput::Text(text) => json!({"realtimeInput":{"text":text}}),
            BrainInput::Audio(pcm) => {
                if pcm.is_empty() || !self.echo.microphone(&pcm) {
                    return Ok(());
                }
                crate::debug::audio("Voice", &pcm, 16000);
                self.audio = true;
                let bytes: Vec<_> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
                json!({"realtimeInput":{"audio":{"mimeType":"audio/pcm;rate=16000","data":STANDARD.encode(bytes)}}})
            }
            BrainInput::ToolResult { command_id, result } => {
                // A cancellation can cross a queued local result.
                let Some((name, _)) = self.pending.remove(&command_id) else {
                    return Ok(());
                };
                json!({"toolResponse":{"functionResponses":[{
                    "id":command_id,"name":name,"response":{"result":media::tool_result(result)}
                }]}})
            }
        };
        send(socket, value).await?;
        self.awaiting_turn = true;
        Ok(())
    }

    fn input_transcript(&mut self, input: &Value) -> Result<Option<BrainEvent>, ModelError> {
        let part = input["text"].as_str().unwrap_or_default();
        let finished = input["finished"] == true;
        if part.is_empty() && (!finished || self.transcript.is_empty()) {
            return Ok(None);
        }
        if self.transcript.len() + part.len() > 16_384 {
            return Err(ModelError::Protocol("Voice transcript too long".into()));
        }
        self.heard_user |= !part.trim().is_empty();
        self.transcript.push_str(part);
        // The turn can end without a final marker. Keep the HUD's user bubble
        // current even when the provider only sends fragments.
        let text = if finished {
            crate::performance::transcript();
            std::mem::take(&mut self.transcript)
        } else {
            self.transcript.clone()
        };
        Ok(Some(BrainEvent::LiveTranscript { text, finished }))
    }

    async fn handle_incoming(
        &mut self,
        ctx: &Ctx,
        destination: &Destination,
        socket: &mut Socket,
        incoming: Option<Value>,
    ) -> Result<Option<bool>, ModelError> {
        let Some(value) = incoming else {
            return Ok(None);
        };
        if let Some(update) = value.get("sessionResumptionUpdate") {
            self.checkpoint_update(update);
        }
        let content = &value["serverContent"];
        if let Destination::Brain(events) = destination
            && crate::performance::current().is_some()
            && content["interrupted"] != true
            && self.echo.allows_activity()
            && let Some(event) = self.input_transcript(&content["inputTranscription"])?
        {
            events.emit(event).await?;
        }
        if let (Destination::Brain(events), Some(call)) = (destination, value.get("toolCall")) {
            if self.resumed && (!self.heard_user || self.scene.observation_id.is_none()) {
                return Err(ModelError::Protocol(
                    "Resumed tool request before fresh speech and screen".into(),
                ));
            }
            self.interrupted = false;
            self.tool_calls(ctx, events, socket, call).await?;
            self.awaiting_turn = true;
            return Ok(Some(false));
        }
        let invalidated = self.receive(ctx, destination, &value).await?;
        if invalidated {
            self.heard_user = false;
            self.previous = None;
            self.encoding.clear();
            self.latest = None;
            self.scene = tools::Scene::default();
        }
        if value["serverContent"]["turnComplete"] == true {
            self.awaiting_turn = false;
        }
        Ok(Some(invalidated))
    }

    async fn tool_calls(
        &mut self,
        ctx: &Ctx,
        events: &Events<BrainEvent>,
        socket: &mut Socket,
        call: &Value,
    ) -> Result<(), ModelError> {
        let calls = call["functionCalls"]
            .as_array()
            .filter(|calls| !calls.is_empty())
            .ok_or_else(|| {
                ModelError::Protocol("Expected a nonempty functionCalls array".into())
            })?;
        let mut ids = HashSet::new();
        let mut batch = Vec::with_capacity(calls.len());
        for call in calls {
            // Without an unambiguous id and name we cannot address a response.
            let id = call["id"].as_str().unwrap_or_default();
            let name = call["name"].as_str().unwrap_or_default();
            let malformed = |reason: &str| {
                let error = ModelError::Protocol(reason.into());
                tools::warn_rejected(name, &call["args"], &error);
                error
            };
            if id.trim().is_empty() || name.trim().is_empty() {
                return Err(malformed(
                    "Live tool call requires a nonempty string id and name",
                ));
            }
            if self.pending.contains_key(id) || !ids.insert(id) {
                return Err(malformed("Duplicate Live tool call id"));
            }
            let args = call.get("args").cloned().unwrap_or_else(|| json!({}));
            batch.push((id, name, tools::update(name, args)));
        }

        // Validate the entire batch before publishing actions, reserving ids or
        // advancing the scene sequence. A retry must not repeat partial work.
        let failures = batch
            .iter()
            .filter(|(_, _, update)| update.is_err())
            .count();
        if failures > 0 {
            self.malformed_calls += failures;
            let responses: Vec<_> = batch
                .into_iter()
                .map(|(id, name, update)| {
                    let reason = match update {
                        Err(error) => error.to_string(),
                        Ok(_) => {
                            "Skipped due to another invalid call. Retry the corrected batch.".into()
                        }
                    };
                    json!({"id":id,"name":name,"response":{"error":reason}})
                })
                .collect();
            send(
                socket,
                json!({"toolResponse":{"functionResponses":responses}}),
            )
            .await?;
            if self.malformed_calls >= MALFORMED_CALL_LIMIT {
                return Err(ModelError::Protocol(format!(
                    "{} consecutive malformed desktop tool calls",
                    self.malformed_calls
                )));
            }
            return Ok(());
        }

        self.malformed_calls = 0;
        let mut validated = Vec::new();
        for (id, name, update) in batch {
            self.pending.insert(id.into(), (name.into(), self.scene));
            validated.push(self.scene.event(ctx, &mut self.seq, id.into(), update?));
        }
        tools::publish(events, validated).await?;
        Ok(())
    }

    // A reply can start playing well before turnComplete. Commit the previous
    // utterance before playback so a genuine interruption starts a fresh one.
    async fn finish_utterance(&mut self, events: &Events<SpeechEvent>) -> Result<(), ModelError> {
        if self.speaking {
            if !self.transcript.is_empty() {
                events
                    .emit(SpeechEvent::Final(std::mem::take(&mut self.transcript)))
                    .await?;
            }
            self.speaking = false;
            events.emit(SpeechEvent::SpeechEnded).await?;
        }
        Ok(())
    }

    async fn receive(
        &mut self,
        ctx: &Ctx,
        destination: &Destination,
        value: &Value,
    ) -> Result<bool, ModelError> {
        let mut invalidated = false;
        let content = &value["serverContent"];
        if content.get("modelTurn").is_some() || content.get("outputTranscription").is_some() {
            self.interrupted = false;
        }
        if let Some(parts) = content["modelTurn"]["parts"].as_array() {
            for part in parts {
                if let Some(data) = part.get("inlineData") {
                    let pcm = decode_audio(data)?;
                    self.echo.speaker(&pcm);
                    match destination {
                        Destination::Brain(events) => events.emit(BrainEvent::Audio(pcm)).await?,
                        Destination::Speech(events) => {
                            self.finish_utterance(events).await?;
                            events.emit(SpeechEvent::Audio(pcm)).await?;
                        }
                    }
                }
                if let Some(text) = part["text"].as_str()
                    && let Destination::Brain(events) = destination
                {
                    events.emit(BrainEvent::TextDelta(text.into())).await?;
                }
            }
        }
        if self.echo.allows_activity() {
            let interrupted = content["interrupted"] == true;
            if interrupted {
                self.echo.interrupted();
                if let Destination::Brain(events) = destination {
                    self.interrupted = true;
                    self.pending.clear();
                    self.deferred_tools.clear();
                    invalidated = true;
                    // Start the replacement HUD turn before publishing its first words.
                    self.transcript.clear();
                    events.emit(BrainEvent::Interrupted).await?;
                    if crate::performance::current().is_some()
                        && let Some(event) = self.input_transcript(&content["inputTranscription"])?
                    {
                        events.emit(event).await?;
                    }
                }
            }
            if let Destination::Speech(events) = destination {
                let text = content["inputTranscription"]["text"]
                    .as_str()
                    .unwrap_or_default();
                if !self.speaking && (interrupted || !text.trim().is_empty()) {
                    self.speaking = true;
                    events.emit(SpeechEvent::BargeIn).await?;
                }
                if self.speaking && !text.is_empty() {
                    self.transcript.push_str(text);
                    events
                        .emit(SpeechEvent::Partial(self.transcript.clone()))
                        .await?;
                }
            }
        }
        if let Destination::Speech(events) = destination
            && content["turnComplete"] == true
        {
            self.finish_utterance(events).await?;
        }
        if let Destination::Brain(events) = destination {
            if let Some(text) = content["inputTranscription"]["text"].as_str() {
                crate::debug::delta("Transcript", text);
            }
            if let Some(text) = content["outputTranscription"]["text"].as_str() {
                events.emit(BrainEvent::TextDelta(text.into())).await?;
            }
            if let Some(ids) = value["toolCallCancellation"]["ids"].as_array() {
                for id in ids {
                    let id = id.as_str().ok_or_else(invalid_response)?;
                    self.deferred_tools.retain(|(cid, _)| cid != id);
                    if let Some((_, original)) = self.pending.remove(id) {
                        invalidated = true;
                        let update = Update::Cancelled(Update::LIVE_TOOL_CANCELLED.into());
                        events
                            .emit(original.event(ctx, &mut self.seq, id.into(), update))
                            .await?;
                    }
                }
            }
            // An interrupted turn still gets a turnComplete. Its replacement
            // has already started sending PCM on this socket.
            if content["turnComplete"] == true && !std::mem::take(&mut self.interrupted) {
                self.transcript.clear();
                events.emit(BrainEvent::Finished).await?;
            }
        }
        Ok(invalidated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_input_transcript_updates_one_bubble_before_final_marker() {
        let mut session = Session::default();
        for (input, expected, finished) in [
            (json!({"text":"stop"}), "stop", false),
            (json!({"text":" sign"}), "stop sign", false),
            (json!({"finished":true}), "stop sign", true),
            (json!({"text":"next"}), "next", false),
        ] {
            assert_eq!(
                session.input_transcript(&input).unwrap(),
                Some(BrainEvent::LiveTranscript { text: expected.into(), finished })
            );
        }
        assert_eq!(session.input_transcript(&Value::Null).unwrap(), None);
    }

    #[test]
    fn replacement_checkpoint_is_isolated_from_late_updates() {
        let slot = LiveCheckpoint::default();
        let session = Session {
            checkpoint: Some(slot.clone()),
            ..Session::default()
        };
        session.checkpoint_update(&json!({"resumable":true,"newHandle":"first"}));
        let replacement = slot.detach();
        session.checkpoint_update(&json!({"resumable":true,"newHandle":"late"}));
        assert_eq!(replacement.0.lock().unwrap().as_deref(), Some("first"));
        session.checkpoint_update(&json!({"resumable":false}));
        assert!(slot.0.lock().unwrap().is_none());
    }

    fn pcm(mime: &str, bytes: &[u8]) -> Value {
        json!({ "mimeType": mime, "data": STANDARD.encode(bytes) })
    }

    #[test]
    fn audio_is_little_endian_16_bit_samples_in_order() {
        let bytes = [0x01, 0x00, 0xff, 0xff, 0x00, 0x80, 0xff, 0x7f];
        for mime in ["audio/pcm;rate=24000", "audio/pcm"] {
            let samples = decode_audio(&pcm(mime, &bytes)).unwrap();
            assert_eq!(samples, [1, -1, i16::MIN, i16::MAX]);
        }
        assert!(decode_audio(&pcm("audio/pcm", &[])).unwrap().is_empty());
    }

    #[test]
    fn a_half_sample_is_rejected_instead_of_silently_dropped() {
        for len in [1, 3, 101] {
            assert!(
                decode_audio(&pcm("audio/pcm", &vec![0; len])).is_err(),
                "{len}"
            );
        }
    }

    #[test]
    fn other_formats_and_malformed_events_are_protocol_errors() {
        let bad = [
            pcm("audio/pcm;rate=16000", &[0, 0]),
            json!({ "data": "AAA=" }),
            json!({ "mimeType": "audio/pcm" }),
            json!({ "mimeType": "audio/pcm", "data": "not base64!" }),
        ];
        for data in bad {
            assert!(
                matches!(decode_audio(&data), Err(ModelError::Protocol(_))),
                "{data}"
            );
        }
    }
}
