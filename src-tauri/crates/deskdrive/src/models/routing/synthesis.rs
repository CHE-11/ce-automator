//! Optional spoken replies for interactive Windows sessions.
use super::{ModelBundle, catalog::local_url, secret};
use crate::models::{Brain, BrainEvent, BrainInput, Ctx, Input, Output, Pcm};
use futures::{StreamExt, stream};
use reqwest::{Client, RequestBuilder};
use serde::{Deserialize, Serialize};
use std::{sync::Arc, time::Duration};

pub const MODELS: &[&str] = &["gpt-4o-mini-tts", "tts-1", "tts-1-hd"];

pub fn voices(model: &str) -> &'static [&'static str] {
    if model == MODELS[0] {
        &[
            "alloy", "ash", "ballad", "cedar", "coral", "echo", "fable", "marin", "nova", "onyx",
            "sage", "shimmer", "verse",
        ]
    } else {
        &[
            "alloy", "ash", "coral", "echo", "fable", "nova", "onyx", "sage", "shimmer",
        ]
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Preferences {
    pub provider: String,
    pub model: String,
    pub voice: String,
    pub endpoint: String,
    pub local_model: String,
    pub local_voice: String,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            provider: String::new(),
            model: MODELS[0].into(),
            voice: "alloy".into(),
            endpoint: "http://127.0.0.1:8880/v1".into(),
            local_model: String::new(),
            local_voice: String::new(),
        }
    }
}

impl Preferences {
    pub fn apply(&self, models: &mut ModelBundle, text_only: bool) -> Result<(), &'static str> {
        self.apply_with_key(
            models,
            text_only,
            secret("OPENAI_API_KEY").map(|s| s.0.clone()),
        )
    }
    pub fn apply_with_key(
        &self,
        models: &mut ModelBundle,
        text_only: bool,
        key: Option<String>,
    ) -> Result<(), &'static str> {
        if text_only || self.provider == "disabled" {
            mute(models);
        } else if !self.provider.is_empty() {
            let speaker = self.speaker(key)?;
            models.brain = Arc::new(Spoken {
                inner: models.brain.clone(),
                speaker: Some(Arc::new(speaker)),
            });
            models.capabilities.brain_audio_output = true;
        }
        Ok(())
    }

    fn speaker(&self, key: Option<String>) -> Result<Speaker, &'static str> {
        let builder = Client::builder()
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none());
        let (builder, url, model, voice) = match self.provider.as_str() {
            "openai-tts" => {
                if !MODELS.contains(&self.model.as_str())
                    || !voices(&self.model).contains(&self.voice.as_str())
                {
                    return Err("Choose an OpenAI speech model and matching voice.");
                }
                if key.is_none() {
                    return Err("Add an OpenAI key in API keys for Text to Speech.");
                }
                (
                    builder,
                    "https://api.openai.com/v1/audio/speech".to_owned(),
                    &self.model,
                    &self.voice,
                )
            }
            "local-tts" => {
                let url = local_url(self.endpoint.trim(), false)?;
                if self.local_model.trim().is_empty() || self.local_voice.trim().is_empty() {
                    return Err("Enter a local model and voice in Text to Speech.");
                }
                (
                    builder.no_proxy(),
                    format!("{}/audio/speech", url.as_str().trim_end_matches('/')),
                    &self.local_model,
                    &self.local_voice,
                )
            }
            _ => return Err("Unknown Text to Speech provider."),
        };
        Ok(Speaker {
            client: builder.build().map_err(|_| "Cannot start speech client.")?,
            url,
            cloud: self.provider == "openai-tts",
            key: key.map(zeroize::Zeroizing::new),
            model: model.trim().into(),
            voice: voice.trim().into(),
        })
    }
}

pub fn mute(models: &mut ModelBundle) {
    models.brain = Arc::new(Spoken {
        inner: models.brain.clone(),
        speaker: None,
    });
    models.capabilities.brain_audio_output = false;
}

struct Speaker {
    key: Option<zeroize::Zeroizing<String>>,
    client: Client,
    url: String,
    cloud: bool,
    model: String,
    voice: String,
}

impl Speaker {
    fn request(&self, text: &str) -> Result<RequestBuilder, &'static str> {
        let mut request = self.client.post(&self.url);
        if self.cloud {
            let key = self.key.as_ref().ok_or("Missing OpenAI key.")?;
            request = request.bearer_auth(key.trim());
        }
        Ok(request.json(&serde_json::json!({
            "model": self.model, "voice": self.voice, "input": text, "response_format": "pcm"
        })))
    }

    async fn speak(&self, text: &str) -> Result<Pcm, Box<dyn std::error::Error + Send + Sync>> {
        let mut response = self.request(text)?.send().await?.error_for_status()?;
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if data.len() + chunk.len() > 24_000 * 60 * 2 {
                return Err("Speech exceeds the one-minute playback queue.".into());
            }
            data.extend_from_slice(&chunk);
        }
        if data.is_empty() || data.len() % 2 != 0 || data.starts_with(b"RIFF") {
            return Err("Expected raw 24 kHz PCM speech.".into());
        }
        Ok(data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| i16::from_le_bytes(b))
            .collect())
    }
}

struct Spoken {
    inner: Arc<dyn Brain>,
    speaker: Option<Arc<Speaker>>,
}

impl Brain for Spoken {
    fn open_session(
        &self,
        ctx: Ctx,
        input: Input<BrainInput>,
        checkpoint: Option<crate::models::LiveCheckpoint>,
        context: crate::models::ConversationContext,
    ) -> Output<BrainEvent> {
        let events = self
            .inner
            .open_session(ctx.clone(), input, checkpoint, context);
        self.synthesize(ctx, events)
    }

    fn open(&self, ctx: Ctx, input: Input<BrainInput>) -> Output<BrainEvent> {
        let events = self.inner.open(ctx.clone(), input);
        self.synthesize(ctx, events)
    }

    fn open_live(
        &self,
        ctx: Ctx,
        input: Input<BrainInput>,
        checkpoint: crate::models::LiveCheckpoint,
    ) -> Output<BrainEvent> {
        let events = self.inner.open_live(ctx.clone(), input, checkpoint);
        self.synthesize(ctx, events)
    }
}

impl Spoken {
    fn synthesize(&self, ctx: Ctx, events: Output<BrainEvent>) -> Output<BrainEvent> {
        let cancel = ctx.cancellation_token.clone();
        let speaker = self.speaker.clone();
        let mut reply = String::new();
        events
            .flat_map(move |event| {
                match &event {
                    Ok(BrainEvent::Audio(_)) => return stream::empty().boxed(),
                    Ok(BrainEvent::TextDelta(delta)) if speaker.is_some() => reply.push_str(delta),
                    Ok(BrainEvent::Interrupted) | Err(_) => reply.clear(),
                    Ok(BrainEvent::Finished) if !reply.trim().is_empty() => {
                        let text = std::mem::take(&mut reply);
                        let cancel = cancel.clone();
                        let speaker = speaker.clone().unwrap();
                        // Keep the turn alive through playback, without blocking the control loop.
                        return stream::once(async move {
                            tokio::select! {
                                biased;
                                _ = cancel.cancelled() => None,
                                result = speaker.speak(text.trim()) => match result {
                                    Ok(pcm) => Some(Ok(BrainEvent::Audio(pcm))),
                                    Err(e) => {
                                        eprintln!("Text to Speech: {e}");
                                        None
                                    }
                                }
                            }
                        })
                        .filter_map(futures::future::ready)
                        .chain(stream::iter([event]))
                        .boxed();
                    }
                    _ => {}
                }
                stream::iter([event]).boxed()
            })
            .boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    struct Reply;

    impl Brain for Reply {
        fn open(&self, _: Ctx, _: Input<BrainInput>) -> Output<BrainEvent> {
            stream::iter([
                Ok(BrainEvent::TextDelta("Hello".into())),
                Ok(BrainEvent::Audio(vec![42])),
                Ok(BrainEvent::TextDelta(" world".into())),
                Ok(BrainEvent::Finished),
            ])
            .boxed()
        }
    }

    fn reply(prefs: Preferences, text_only: bool) -> Output<BrainEvent> {
        let mut models = super::super::build_models(&Default::default()).unwrap();
        models.brain = Arc::new(Reply);
        prefs.apply(&mut models, text_only).unwrap();
        let ctx = Ctx {
            session_id: "test".into(),
            generation_id: 1,
            deadline: tokio::time::Instant::now() + Duration::from_secs(5),
            cancellation_token: Default::default(),
        };
        models.brain.open(ctx, stream::empty().boxed())
    }

    #[tokio::test]
    async fn native_and_muted_replies_keep_text() {
        for (provider, text_only, audible) in [
            ("", false, true),
            ("disabled", false, false),
            ("openai-tts", true, false),
        ] {
            let prefs = Preferences {
                provider: provider.into(),
                ..Default::default()
            };
            let mut events = reply(prefs, text_only);
            let mut text = String::new();
            let mut audio = false;
            while let Some(event) = events.next().await {
                match event.unwrap() {
                    BrainEvent::TextDelta(delta) => text.push_str(&delta),
                    BrainEvent::Audio(_) => audio = true,
                    _ => {}
                }
            }
            assert_eq!(text, "Hello world");
            assert_eq!(audio, audible);
        }
    }

    #[tokio::test]
    async fn local_speech_replaces_native_audio_before_finish() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut prefs = Preferences {
            provider: "local-tts".into(),
            endpoint: "https://example.org/v1".into(),
            local_model: "demo".into(),
            local_voice: "test".into(),
            ..Default::default()
        };
        assert!(prefs.speaker(None).is_err());
        prefs.endpoint = format!("http://{}/v1/", server.local_addr().unwrap());
        let responder = tokio::spawn(async move {
            let (mut socket, _) = server.accept().await.unwrap();
            let mut request = Vec::new();
            loop {
                let mut buf = [0; 1024];
                let n = socket.read(&mut buf).await.unwrap();
                assert_ne!(n, 0);
                request.extend_from_slice(&buf[..n]);
                if request.ends_with(b"}") {
                    break;
                }
            }
            let request = String::from_utf8(request).unwrap();
            assert!(request.starts_with("POST /v1/audio/speech "));
            assert!(!request.to_lowercase().contains("authorization:"));
            let (_, body) = request.split_once("\r\n\r\n").unwrap();
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(body).unwrap(),
                serde_json::json!({
                    "input":"Hello world", "model":"demo", "voice":"test", "response_format":"pcm"
                })
            );
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\n\x01\x00\xff\xff")
                .await
                .unwrap();
        });
        let events = reply(prefs, false).collect::<Vec<_>>().await;
        responder.await.unwrap();
        assert!(matches!(
            &events[..],
            [
                Ok(BrainEvent::TextDelta(_)),
                Ok(BrainEvent::TextDelta(_)),
                Ok(BrainEvent::Audio(samples)),
                Ok(BrainEvent::Finished)
            ] if samples == &[1, -1]
        ));
    }
}
