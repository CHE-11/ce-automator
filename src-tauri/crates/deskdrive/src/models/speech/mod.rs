mod openai;
mod realtime;
pub mod vad;

use std::sync::Arc;

use futures::{StreamExt, stream};

use super::{Ctx, Input, ModelError, Output, Pcm, ProfileConfig, Speech, SpeechEvent};

pub(crate) fn append_wav(bytes: &mut Vec<u8>, pcm: &[i16], rate: u32) {
    let size = (pcm.len() * 2) as u32;
    bytes.extend(b"RIFF");
    bytes.extend((36 + size).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16_u32.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes()); // PCM
    bytes.extend(1_u16.to_le_bytes()); // mono
    bytes.extend((rate).to_le_bytes());
    bytes.extend((rate * 2).to_le_bytes());
    bytes.extend(2_u16.to_le_bytes());
    bytes.extend(16_u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(size.to_le_bytes());
    bytes.extend(pcm.iter().flat_map(|s| s.to_le_bytes()));
}

/// Already-transcribed input bypasses STT. Speech::open accepts only PCM, so
/// passthrough also forwards raw audio unchanged for an audio-capable brain.
pub fn passthrough(text: impl Into<String>) -> SpeechEvent {
    SpeechEvent::Final(text.into())
}

impl SpeechEvent {
    /// The frozen event contract uses SpeechStarted to interrupt local playback.
    #[allow(non_upper_case_globals)]
    pub const BargeIn: Self = Self::SpeechStarted;
}

struct Disabled;
pub(super) struct Passthrough;

impl Speech for Disabled {
    fn open(&self, _: Ctx, _: Input<Pcm>) -> Output<SpeechEvent> {
        stream::empty().boxed()
    }
}

impl Speech for Passthrough {
    fn open(&self, ctx: Ctx, pcm: Input<Pcm>) -> Output<SpeechEvent> {
        futures::stream::unfold(Some((ctx.cancellation_token, pcm)), |state| async move {
            let (cancel, mut pcm) = state?;
            tokio::select! {
                biased;
                _ = cancel.cancelled() => Some((Err(ModelError::Cancelled), None)),
                frame = pcm.next() => {
                    frame.map(|audio| (Ok(SpeechEvent::Audio(audio)), Some((cancel, pcm))))
                }
            }
        })
        .boxed()
    }
}

pub fn build(
    profile: &ProfileConfig,
    api_key: Option<&str>,
) -> Result<Arc<dyn Speech>, ModelError> {
    match profile.adapter.as_str() {
        "disabled" => Ok(Arc::new(Disabled)),
        "passthrough" => Ok(Arc::new(Passthrough)),
        "gemini-live" => Ok(Arc::new(super::brain::gemini_live::Live::new(
            profile, api_key,
        )?)),
        "openai-transcription" | "openai-transcribe" | "openai-stt" => {
            if matches!(
                profile.model.as_deref(),
                Some("gpt-live-transcribe" | "gpt-realtime-whisper")
            ) {
                Ok(Arc::new(realtime::Realtime::new(profile, api_key)?))
            } else {
                Ok(Arc::new(openai::Transcriber::new(profile, api_key)?))
            }
        }
        _ => Err(ModelError::Config("Unknown speech adapter".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_passthrough_preserves_whitespace_and_unicode() {
        assert_eq!(
            passthrough("  你好\n"),
            SpeechEvent::Final("  你好\n".into())
        );
    }
}
