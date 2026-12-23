//! Session-local input selection. Only the active recognizer opens a stream.
use super::*;
use std::time::Instant;

#[derive(Clone)]
pub struct MicrophoneControl {
    talk: Option<crate::control::PushToTalk>,
    recording: Arc<AtomicU64>,
    pub muted: Arc<std::sync::atomic::AtomicBool>,
    selected: watch::Sender<Option<String>>,
    level: Arc<Mutex<Option<(Instant, u8)>>>,
}

pub fn interactive_audio() -> (Arc<dyn AudioBackend>, MicrophoneControl) {
    interactive_with_gate(None)
}

pub fn talk_audio(talk: crate::control::PushToTalk) -> (Arc<dyn AudioBackend>, MicrophoneControl) {
    interactive_with_gate(Some(talk))
}

fn interactive_with_gate(
    talk: Option<crate::control::PushToTalk>,
) -> (Arc<dyn AudioBackend>, MicrophoneControl) {
    let control = MicrophoneControl {
        talk,
        recording: Default::default(),
        muted: Default::default(),
        selected: watch::channel(None).0,
        level: Default::default(),
    };
    let audio = CpalAudio {
        control: Some(control.clone()),
        ..Default::default()
    };
    (Arc::new(audio), control)
}

fn devices() -> Result<impl Iterator<Item = (String, Device)>, AudioError> {
    let inputs = cpal::default_host().input_devices().map_err(unavailable)?;
    Ok(inputs.filter_map(|device| Some((device.id().ok()?.to_string(), device))))
}

fn loudness(pcm: &[i16]) -> u8 {
    // Map RMS from -60 dBFS to -6 dBFS onto the mic capsule.
    let energy = pcm.iter().map(|&s| f32::from(s).powi(2)).sum::<f32>();
    let rms = (energy / pcm.len().max(1) as f32).sqrt() / 32768.;
    ((20. * rms.log10() + 60.) * (100. / 54.)).clamp(0., 100.) as u8
}

impl MicrophoneControl {
    pub fn choices() -> Result<Vec<(String, String)>, AudioError> {
        Ok(devices()?
            .map(|(id, device)| {
                let label = device
                    .description()
                    .map(|info| info.name().to_owned())
                    .unwrap_or_else(|_| "Microphone".to_owned());
                (id, label)
            })
            .collect())
    }

    pub fn selected(&self) -> Option<String> {
        self.selected.borrow().clone()
    }

    pub fn select(&self, id: Option<String>) {
        self.selected.send_if_modified(|current| {
            if *current == id {
                return false;
            }
            *current = id;
            true
        });
    }

    pub fn recording(&self) -> bool {
        self.talk
            .as_ref()
            .and_then(|t| t.active_hold())
            .is_some_and(|id| self.recording.load(Ordering::Acquire) == id)
    }

    pub fn level(&self) -> u8 {
        self.level
            .lock()
            .unwrap()
            .filter(|(at, _)| at.elapsed() < Duration::from_millis(160))
            .map_or(0, |(_, value)| value)
    }

    pub(super) fn capture(&self) -> BoxStream<'static, Result<Pcm, AudioError>> {
        if let Some(talk) = self.talk.clone() {
            use futures::StreamExt;
            let Some(id) = talk.active_hold() else {
                return futures::stream::empty().boxed();
            };
            let control = self.clone();
            let selected = self.selected();
            // The caller owns the WASAPI stream. Dropping the hold drops the device,
            // even when no packets arrive or the model is busy.
            return futures::stream::try_unfold(None, move |input| {
                let control = control.clone();
                let talk = talk.clone();
                let selected = selected.clone();
                async move {
                    let mut input = match input {
                        Some(input) => input,
                        None => {
                            let input = Input::open(selected, control.muted.clone(), Some((talk.clone(), id))).await?;
                            if talk.active_hold() != Some(id) { return Ok(None); }
                            *control.level.lock().unwrap() = None;
                            control.recording.store(id, Ordering::Release);
                            input
                        }
                    };
                    let pcm = tokio::select! {
                        biased;
                        Some(error) = input.errors.recv() => return Err(error),
                        packet = input.samples.recv() => packet.ok_or_else(|| unavailable("Microphone disconnected"))??,
                    };
                    if talk.active_hold() != Some(id) { return Ok(None); }
                    *control.level.lock().unwrap() = Some((Instant::now(), loudness(&pcm)));
                    Ok(Some((pcm, Some(input))))
                }
            }).boxed();
        }
        // Hardware already has a bounded queue. Don't accumulate a second
        // backlog between a device switch and the speech recognizer.
        let (tx, rx) = mpsc::channel(1);
        let control = self.clone();
        tokio::spawn(async move {
            if let Err(error) = control
                .forward(&tx, |id| Input::open(id, control.muted.clone(), None))
                .await
            {
                let _ = tx.send(Err(error)).await;
            }
        });
        capture_stream(rx)
    }

    async fn forward<S, F: Future<Output = Result<Input<S>, AudioError>>>(
        &self,
        tx: &mpsc::Sender<Result<Pcm, AudioError>>,
        open: impl Fn(Option<String>) -> F,
    ) -> Result<(), AudioError> {
        let mut selection = self.selected.subscribe();
        let mut active = selection.borrow_and_update().clone();
        let mut input = open(active.clone()).await?;
        loop {
            tokio::select! {
                biased;
                _ = tx.closed() => return Ok(()),
                _ = selection.changed() => {
                    let next = selection.borrow_and_update().clone();
                    if next == active {
                        continue;
                    }
                    // Each device owns its queue. A failed open leaves the old
                    // stream intact, and a successful swap drops its backlog.
                    match open(next.clone()).await {
                        Ok(replacement) => {
                            input = replacement;
                            active = next;
                            *self.level.lock().unwrap() = None;
                        }
                        Err(error) => {
                            tracing::warn!("Cannot switch microphone: {error}");
                            self.selected.send_if_modified(|wanted| {
                                if *wanted != next {
                                    return false;
                                }
                                *wanted = active.clone();
                                true
                            });
                        }
                    }
                }
                Some(error) = input.errors.recv() => return Err(error),
                Some(packet) = input.samples.recv() => {
                    let mut pcm = packet?;
                    if self.muted.load(std::sync::atomic::Ordering::Relaxed) { pcm.fill(0); }
                    *self.level.lock().unwrap() = Some((Instant::now(), loudness(&pcm)));
                    if tx.send(Ok(pcm)).await.is_err() {
                        return Ok(());
                    }
                }
            }
        }
    }
}

struct Input<S> {
    _stream: S,
    samples: mpsc::Receiver<Result<Pcm, AudioError>>,
    errors: mpsc::Receiver<AudioError>,
}

impl Input<Stream> {
    async fn open(
        id: Option<String>,
        muted: Arc<AtomicBool>,
        hold: Option<(crate::control::PushToTalk, u64)>,
    ) -> Result<Self, AudioError> {
        tokio::task::spawn_blocking(move || {
            let device = match id {
                None => None,
                Some(id) => Some(
                    devices()?
                        .find(|(key, _)| *key == id)
                        .ok_or_else(|| unavailable("Selected microphone is unavailable"))?
                        .1,
                ),
            };
            // The recognizer can pause for a screen capture or an HTTP response.
            // Buffer up to three seconds per device without blocking WASAPI.
            let (tx, samples) = mpsc::channel(3 * 16_000 / CAPTURE_SAMPLES);
            let (failed, errors) = mpsc::channel(1);
            Ok(Self {
                _stream: microphone(device, tx, failed, Some(muted), hold)?,
                samples,
                errors,
            })
        })
        .await
        .map_err(unavailable)?
    }
}

#[test]
fn session_choice_and_meter_are_independent_of_hardware() {
    let (_, control) = interactive_audio();
    let mut changes = control.selected.subscribe();
    control.select(Some("usb".into()));
    assert_eq!(changes.borrow_and_update().as_deref(), Some("usb"));
    control.select(Some("usb".into()));
    assert!(!changes.has_changed().unwrap());
    assert!(interactive_audio().1.selected().is_none());
    control.select(None);
    assert!(control.selected().is_none());
    assert_eq!(loudness(&[0; 320]), 0);
    assert_eq!(loudness(&[i16::MIN; 320]), 100);
    assert!(loudness(&[200; 320]) < loudness(&[-5000; 320]));
    *control.level.lock().unwrap() = Some((Instant::now() - Duration::from_secs(1), 90));
    assert_eq!(control.level(), 0);
}

#[tokio::test]
async fn microphone_swap_keeps_the_recognizer_and_rolls_back_failed_opens() {
    let (_, control) = interactive_audio();
    let (tx, mut speech) = mpsc::channel(1);
    let (devices, mut opened) = mpsc::unbounded_channel();
    let worker = control.clone();
    let task = tokio::spawn(async move {
        worker
            .forward(&tx, |id| {
                let devices = devices.clone();
                async move {
                    if id.as_deref() == Some("missing") {
                        return Err(unavailable("disconnected"));
                    }
                    let (source, samples) = mpsc::channel(1);
                    let (failed, errors) = mpsc::channel(1);
                    devices.send((id, source)).unwrap();
                    Ok(Input {
                        _stream: failed,
                        samples,
                        errors,
                    })
                }
            })
            .await
    });
    tokio::time::timeout(Duration::from_secs(3), async {
        let (id, first) = opened.recv().await.unwrap();
        assert_eq!(id, None);
        first.send(Ok(vec![0; 320])).await.unwrap();
        assert_eq!(speech.recv().await.unwrap().unwrap(), vec![0; 320]);
        control.select(Some("usb".into()));
        let (id, second) = opened.recv().await.unwrap();
        assert_eq!(id.as_deref(), Some("usb"));
        first.closed().await;
        let mut selected = control.selected.subscribe();
        control.select(Some("missing".into()));
        selected
            .wait_for(|id| id.as_deref() == Some("usb"))
            .await
            .unwrap();
        second.send(Ok(vec![5000; 320])).await.unwrap();
        assert_eq!(speech.recv().await.unwrap().unwrap(), vec![5000; 320]);
        assert!(control.level() > 0);
        drop(speech);
        task.await.unwrap().unwrap();
        second.closed().await;
    })
    .await
    .unwrap();
}
