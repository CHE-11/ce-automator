use super::*;
use crate::models::{BrainInput, Ctx, Speech, SpeechEvent};
use futures::{StreamExt, future::BoxFuture, stream};
use tokio::sync::watch;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct State {
    pub playing: bool,
    pub id: u64,
    pub down: bool,
    pub discard: bool,
    muted: bool,
}

/// One per session. Even a press and release between owner polls changes id,
/// so a silent tap still interrupts. Only the latest hold can submit.
#[derive(Clone, Debug, Default)]
pub struct PushToTalk(watch::Sender<State>);

impl PushToTalk {
    pub(super) fn subscribe(&self) -> watch::Receiver<State> {
        self.0.subscribe()
    }

    pub(crate) fn playing(&self, playing: bool) {
        self.0.send_if_modified(|s| {
            if s.playing == playing {
                return false;
            }
            s.playing = playing;
            if !playing {
                s.discard = true;
                s.down = false;
            }
            true
        });
    }

    pub fn press(&self) -> bool {
        self.0.send_if_modified(|s| {
            if !s.playing || s.down {
                return false;
            }
            s.id = s.id.wrapping_add(1);
            s.down = true;
            s.discard = s.muted;
            true
        })
    }

    pub fn release(&self) {
        self.0.send_if_modified(|s| std::mem::take(&mut s.down));
    }

    pub fn abort(&self) {
        self.0.send_modify(|s| {
            s.discard = true;
            s.down = false;
        });
    }

    pub fn mute(&self, muted: bool) {
        self.0.send_modify(|s| {
            s.muted = muted;
            s.discard |= muted;
        });
    }

    pub(crate) fn active_hold(&self) -> Option<u64> {
        let s = self.0.borrow();
        (s.down && !s.discard).then_some(s.id)
    }

    pub fn held(&self) -> bool {
        let s = self.0.borrow();
        s.down && !s.discard
    }
}

pub(super) type Turn = BoxFuture<'static, Result<Option<BrainInput>, ControlError>>;

pub(super) fn record(
    audio: Arc<dyn AudioBackend>,
    mut key: watch::Receiver<State>,
    id: u64,
    speech: Arc<dyn Speech>,
    duplex: bool,
    mut ctx: Ctx,
    timeout: Duration,
) -> Turn {
    Box::pin(async move {
        let _cancel = ctx.cancellation_token.clone().drop_guard();
        let mut pcm = Vec::new();
        {
            let s = *key.borrow_and_update();
            if s.id != id || !s.down || s.discard {
                return Ok(None);
            }
            let mut mic = audio.capture_16k();
            loop {
                tokio::select! {
                    biased;
                    _ = key.changed() => {
                        let s = *key.borrow_and_update();
                        if s.id != id || s.discard { return Ok(None) }
                        if !s.down { break }
                    }
                    frame = mic.next() => {
                        let frame = frame.ok_or_else(|| AudioError::Capture("Microphone disconnected".into()))??;
                        if pcm.len() + frame.len() > 16000 * 300 {
                            return Err(AudioError::Capture("Recording exceeded five minutes".into()).into());
                        }
                        pcm.extend(frame);
                    }
                }
            }
        } // Drop the hardware stream before opening any model connection.
        // Reject taps and digital silence, including isolated clicks.
        if pcm
            .chunks_exact(160)
            .filter(|block| {
                block.iter().map(|&s| i64::from(s).pow(2)).sum::<i64>() > 160 * 100 * 100
            })
            .take(4)
            .count()
            < 4
        {
            return Ok(None);
        }
        if duplex {
            return Ok(Some(BrainInput::Audio(pcm)));
        }
        ctx.deadline = Instant::now() + timeout;
        let deadline = ctx.deadline;
        let packets = stream::unfold((pcm, 0), |(pcm, offset)| async move {
            let end = (offset + 320).min(pcm.len());
            (end > offset).then(|| (pcm[offset..end].to_vec(), (pcm, end)))
        });
        let mut events = speech.open(ctx, packets.boxed());
        let mut words = Vec::new();
        while let Some(event) = tokio::time::timeout_at(deadline, events.next())
            .await
            .map_err(|_| ModelError::DeadlineExceeded)?
        {
            if let SpeechEvent::Final(text) = event? {
                words.push(text);
            }
        }
        let text = words.join(" ");
        Ok((!text.trim().is_empty()).then_some(BrainInput::Text(text)))
    })
}
