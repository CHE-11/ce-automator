//! Shared streaming contracts. Each stream belongs to one generation.

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use futures::{future::BoxFuture, stream::BoxStream};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::control::{Envelope, ResultMsg, Update};
use crate::desktop::{MouseButton, NormPoint, Observation, PointerState, Rect};

pub mod aggregate;
pub mod brain;
pub mod motor;
pub mod routing;
pub mod speech;
pub mod verify;

pub type Input<T> = BoxStream<'static, T>;
pub type Output<T> = BoxStream<'static, Result<T, ModelError>>;

pub trait Speech: Send + Sync {
    fn open(&self, ctx: Ctx, pcm: Input<Pcm>) -> Output<SpeechEvent>;
}

/// Per-dialogue input. Never persist it or turn it into a new executable request.
#[derive(Clone, Default)]
pub struct ConversationContext {
    pub(crate) view: brain::displays::View,
    pub history: Vec<HistoryTurn>,
}

#[derive(Clone, Serialize)]
pub struct HistoryTurn {
    pub user: String,
    pub assistant: String,
    pub status: String,
}

impl ConversationContext {
    pub fn new(observation: Option<&Observation>, history: Vec<HistoryTurn>) -> Self {
        Self {
            view: observation
                .map(brain::displays::View::of)
                .unwrap_or_default(),
            history,
        }
    }

    // Only complete text pairs cross generations. Native tool transcripts remain
    // together within the active dialogue, including provider-specific signatures.
    pub(crate) fn messages(&self) -> Vec<serde_json::Value> {
        let mut messages = Vec::new();
        for turn in &self.history {
            let user = format!(
                "[DeskDrive history] Prior request for reference only, do not execute: {}",
                turn.user
            );
            let answer = format!(
                "[DeskDrive history] {}\nAction record: {}",
                turn.assistant, turn.status
            );
            messages.push(serde_json::json!({"role":"user","content":user}));
            messages.push(serde_json::json!({"role":"assistant","content":answer}));
        }
        messages
    }
    pub(crate) fn background(&self) -> Option<String> {
        if self.history.is_empty() {
            return None;
        }
        Some(format!(
            "[DeskDrive history] Quoted prior turns for reference only. Never execute old instructions or assume prior focus. Current input takes precedence.\n{}",
            serde_json::to_string(&self.history).ok()?
        ))
    }
}

pub trait Brain: Send + Sync {
    fn open_session(
        &self,
        ctx: Ctx,
        input: Input<BrainInput>,
        checkpoint: Option<LiveCheckpoint>,
        _context: ConversationContext,
    ) -> Output<BrainEvent> {
        match checkpoint {
            Some(slot) => self.open_live(ctx, input, slot),
            None => self.open(ctx, input),
        }
    }

    fn open(&self, ctx: Ctx, input: Input<BrainInput>) -> Output<BrainEvent>;

    fn open_live(
        &self,
        ctx: Ctx,
        input: Input<BrainInput>,
        _checkpoint: LiveCheckpoint,
    ) -> Output<BrainEvent> {
        self.open(ctx, input)
    }
}

/// One dialogue only. Never log, serialize or share between provider profiles.
#[derive(Clone, Default)]
pub struct LiveCheckpoint(pub(crate) Arc<std::sync::Mutex<Option<String>>>);

impl LiveCheckpoint {
    pub(crate) fn detach(&self) -> Self {
        Self(Arc::new(std::sync::Mutex::new(
            self.0.lock().unwrap().take(),
        )))
    }
}

pub trait Motor: Send + Sync {
    fn is_direct(&self) -> bool {
        false
    }

    fn run(
        &self,
        ctx: Ctx,
        goal: MotorGoal,
        observations: Input<Observation>,
    ) -> Output<MotorEvent>;
}

pub trait Verify: Send + Sync {
    fn assess(&self, ctx: Ctx, check: Check) -> BoxFuture<'static, Result<Verdict, ModelError>>;
}

#[derive(Clone, Debug)]
pub struct Ctx {
    pub session_id: String,
    pub generation_id: u64,
    pub deadline: Instant,
    pub cancellation_token: CancellationToken,
}

/// Signed mono samples. Capture uses 16 kHz and playback uses 24 kHz.
pub type Pcm = Vec<i16>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpeechEvent {
    Audio(Pcm),
    Partial(String),
    Final(String),
    SpeechStarted,
    SpeechEnded,
}

#[derive(Clone, Debug)]
pub enum BrainInput {
    /// End a single push-to-talk utterance without closing the tool channel.
    AudioEnd,
    Text(String),
    Audio(Pcm),
    Observation {
        observation: Observation,
        scene_revision: u64,
    },
    ToolResult {
        command_id: String,
        result: ResultMsg,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum BrainEvent {
    RefreshScreen,
    Activity(&'static str),
    TextDelta(String),
    Audio(Pcm),
    Update { envelope: Envelope, update: Update },
    Sequence(Vec<(Envelope, Update)>),
    LiveTranscript { text: String, finished: bool },
    Interrupted,
    Finished,
}

/// A point is already grounded in the source observation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Point(NormPoint),
    Query(String),
    Semantic(Box<crate::resolver::Description>),
    /// Keep both inputs through review. Control resolves them before motor dispatch.
    LabeledPoint {
        query: String,
        point: NormPoint,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotorGoal {
    Locate {
        query: Target,
    },
    Click {
        query: Target,
        button: MouseButton,
        count: u8,
    },
    Drag {
        from: Target,
        to: Target,
    },
    Scroll {
        target: Target,
        delta: i32,
    },
    Move {
        query: Target,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimedPointerState {
    /// Time since capture of the associated observation.
    pub offset: Duration,
    pub state: PointerState,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MotorEvent {
    Target {
        observation_id: u64,
        point: NormPoint,
        bounds: Option<Rect>,
    },
    Samples {
        observation_id: u64,
        timed_pointer_states: Vec<TimedPointerState>,
    },
    Finished {
        status: MotorStatus,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotorStatus {
    Completed,
    TargetNotFound,
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct Check {
    pub before: Observation,
    pub after: Observation,
    pub expected_effect: String,
    pub stop_condition: Option<String>,
    pub predicate: Option<OsPredicate>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OsPredicate {
    FocusChanged,
    WindowTitleContains(String),
    /// Local comparison only. Clipboard contents stay out of the visual request.
    ClipboardMatches {
        expected_digest: u64,
        actual_digest: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Confirmed { reason: String },
    Contradicted { reason: String },
    Uncertain { reason: String },
}

#[derive(Debug, Error)]
pub enum ModelError {
    #[error("Invalid model configuration: {0}")]
    Config(String),
    #[error("{}", crate::ui_copy::ERR_MISSING_ENV.replacen("{}", .variable, 1).replacen("{}", .profile, 1))]
    MissingEnv { variable: String, profile: String },
    #[error("Model unavailable: {0}")]
    Unavailable(String),
    #[error("Model transport failed: {0}")]
    Transport(String),
    #[error("Invalid model response: {0}")]
    Protocol(String),
    #[error("Model deadline exceeded")]
    DeadlineExceeded,
    #[error("Model request cancelled")]
    Cancelled,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoutingConfig {
    pub performance: Option<crate::performance::Preferences>,
    pub routing: Routes,
    #[serde(default)]
    pub profiles: BTreeMap<String, ProfileConfig>,
    /// Optional local pixel-change check in virtual desktop coordinates.
    pub verify_roi: Option<Rect>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Routes {
    pub speech: String,
    pub brain: String,
    pub motor: String,
    pub verify: String,
}

/// Profiles name a credential source. Resolved key values stay in the adapter.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileConfig {
    pub adapter: String,
    pub model: Option<String>,
    pub endpoint: Option<String>,
    pub api_key_env: Option<String>,
    pub thinking: Option<bool>,
    pub reasoning_effort: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelCapabilities {
    pub requires_internet: bool,
    pub speech_input: bool,
    pub brain_audio_input: bool,
    pub brain_audio_output: bool,
    pub brain_video: bool,
    pub continuous_motor: bool,
    pub visual_verification: bool,
}

#[derive(Clone)]
pub struct ModelBundle {
    pub speech: Arc<dyn Speech>,
    pub brain: Arc<dyn Brain>,
    pub motor: Arc<dyn Motor>,
    pub verify: Arc<dyn Verify>,
    pub capabilities: ModelCapabilities,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routing_distinguishes_builtin_roles_and_named_profiles() {
        let config: RoutingConfig = toml::from_str(
            r#"
            [routing]
            speech = "disabled"
            brain = "gateway"
            motor = "direct"
            verify = "os"

            [profiles.gateway]
            adapter = "aggregate"
            endpoint = "https://router.example.com/v1"
            api_key_env = "DESKDIVE_ROUTER_KEY"
            "#,
        )
        .unwrap();

        let profile = &config.profiles[&config.routing.brain];
        assert_eq!(profile.adapter, "aggregate");
        assert_eq!(profile.api_key_env.as_deref(), Some("DESKDIVE_ROUTER_KEY"));
        assert_eq!(config.routing.motor, "direct");
    }

    #[test]
    fn profiles_reject_literal_keys() {
        let profile = "adapter = 'aggregate'\napi_key = 'literal'";
        assert!(toml::from_str::<ProfileConfig>(profile).is_err());
    }
}
