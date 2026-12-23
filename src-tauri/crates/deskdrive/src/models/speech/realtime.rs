use super::*;
use crate::models::brain::transport::{Transport, output};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures::SinkExt;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

pub struct Realtime(Transport, String);

impl Realtime {
    pub fn new(profile: &ProfileConfig, key: Option<&str>) -> Result<Self, ModelError> {
        let mut url = url::Url::parse(profile.endpoint_url()?)
            .map_err(|_| ModelError::Config("Invalid speech URL".into()))?;
        let scheme = match url.scheme() {
            "http" => "ws",
            "https" => "wss",
            _ => return Err(ModelError::Config("Expected an HTTP base URL".into())),
        };
        url.set_scheme(scheme)
            .map_err(|_| ModelError::Config("Invalid speech URL".into()))?;
        Ok(Self(
            Transport::new(url.as_str(), key, "authorization")?,
            profile.model.clone().unwrap_or_default(),
        ))
    }
}

fn packet(pcm: &[i16]) -> String {
    // 16 kHz mono to 24 kHz, three little-endian output samples per pair.
    let mut bytes = Vec::with_capacity(pcm.len() * 3);
    for pair in pcm.chunks(2) {
        let a = i32::from(pair[0]);
        let b = i32::from(*pair.last().unwrap());
        for v in [a, (a + 2 * b) / 3, b] {
            bytes.extend_from_slice(&(v as i16).to_le_bytes());
        }
    }
    if crate::debug::enabled() {
        let samples: Vec<_> = bytes.chunks_exact(2)
            .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        crate::debug::audio("Speech input", &samples, 24000);
    }
    STANDARD.encode(bytes)
}

impl Speech for Realtime {
    fn open(&self, ctx: Ctx, mut pcm: Input<Pcm>) -> Output<SpeechEvent> {
        let transport = self.0.clone();
        let model = self.1.clone();
        output(ctx, move |events| async move {
            let mut ws = transport.connect("/realtime?intent=transcription").await?;
            let failed = |_| ModelError::Transport("Realtime speech connection failed".into());
            let update = json!({"type":"session.update","session":{"type":"transcription","audio":{"input":{"format":{"type":"audio/pcm","rate":24000},"transcription":{"model":model},"turn_detection":null}}}});
            ws.send(Message::text(update.to_string()))
                .await
                .map_err(failed)?;
            let mut ready = false;
            let mut ending = false;
            let mut pending = 0;
            let mut voiced = false;
            let mut samples = 0;
            let mut silence = 0;
            let settings = crate::performance::current();
            let mut detector = super::vad::Detector::default();
            let mut partial = String::new();
            loop {
                tokio::select! {
                    frame=pcm.next(),if ready && !ending=>{
                        if let Some(frame)=frame{
                            if frame.is_empty(){continue}
                            samples+=frame.len();
                            let active = if let Some(p)=settings {
                                let onset=detector.push(&frame,p);
                                onset || (voiced && detector.level >= p.sensitivity.clamp(150,2500)/2)
                            }else{frame.iter().any(|v| v.unsigned_abs()>600)};
                            if active{
                                silence=0;
                                if !voiced{crate::debug::speech_start();events.emit(SpeechEvent::SpeechStarted).await?;}
                                voiced=true;
                            }else{silence+=frame.len();}
                            let append=json!({"type":"input_audio_buffer.append","audio":packet(&frame)});
                            ws.send(Message::text(append.to_string())).await.map_err(failed)?;
                            if !(voiced && silence>=settings.map_or(9600,|p|p.endpoint(600,samples-silence))) && samples<16_000*25{continue}
                        }else{ending=true;}
                        if samples>=1600 {
                            let action=if voiced || !partial.is_empty(){"input_audio_buffer.commit"}else{"input_audio_buffer.clear"};
                            if action.ends_with("commit"){crate::debug::speech_end(std::time::Duration::from_secs_f64(silence as f64/16000.));pending+=1;}
                            ws.send(Message::text(json!({"type":action}).to_string())).await.map_err(failed)?;
                        }
                        samples=0;voiced=false;silence=0;detector=super::vad::Detector::default();
                        if ending && pending==0{return Ok(())}
                    }
                    msg=ws.next()=>{
                        let msg=msg.ok_or_else(||ModelError::Transport("Speech socket closed".into()))?.map_err(failed)?;
                        let Message::Text(text)=msg else {continue};
                        let v:Value=serde_json::from_str(&text).map_err(|_|ModelError::Protocol("Invalid speech event".into()))?;
                        match v["type"].as_str().unwrap_or_default(){
                            "session.updated"|"transcription_session.updated"=>ready=true,
                            "conversation.item.input_audio_transcription.delta"=>{
                                if let Some(delta)=v["delta"].as_str(){partial.push_str(delta);events.emit(SpeechEvent::Partial(partial.clone())).await?;}
                            }
                            "conversation.item.input_audio_transcription.completed"=>{
                                let transcript=v["transcript"].as_str().unwrap_or(&partial).trim();
                                if !transcript.is_empty(){events.emit(SpeechEvent::Final(transcript.into())).await?;}
                                events.emit(SpeechEvent::SpeechEnded).await?;
                                partial.clear();
                                pending=(pending-1).max(0);
                                if ending && pending==0{return Ok(())}
                            }
                            "error"|"conversation.item.input_audio_transcription.failed"=>return Err(ModelError::Protocol("Realtime transcription rejected. Check the model, API key and account access.".into())),
                            _=>{}
                        }
                    }
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn streams_before_commit_and_finalizes_on_stop() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("ws://{}/v1", listener.local_addr().unwrap());
        let speech = Realtime(
            Transport::new(&base, None, "authorization").unwrap(),
            "gpt-live-transcribe".into(),
        );
        let server = tokio::spawn(async move {
            let mut socket = tokio_tungstenite::accept_async(listener.accept().await.unwrap().0)
                .await
                .unwrap();
            let msg = socket.next().await.unwrap().unwrap();
            assert!(msg.to_text().unwrap().contains("session.update"));
            socket
                .send(Message::text(r#"{"type":"session.updated"}"#))
                .await
                .unwrap();
            let msg = socket.next().await.unwrap().unwrap();
            let value: Value = serde_json::from_str(msg.to_text().unwrap()).unwrap();
            assert_eq!(
                STANDARD
                    .decode(value["audio"].as_str().unwrap())
                    .unwrap()
                    .len(),
                9600
            );
            for delta in ["hi", " there"] {
                socket.send(Message::text(json!({"type":"conversation.item.input_audio_transcription.delta","delta":delta}).to_string())).await.unwrap();
            }
            assert!(
                socket
                    .next()
                    .await
                    .unwrap()
                    .unwrap()
                    .to_text()
                    .unwrap()
                    .contains("input_audio_buffer.commit")
            );
            socket.send(Message::text(r#"{"type":"conversation.item.input_audio_transcription.completed","transcript":"Hi there!"}"#)).await.unwrap();
        });
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let ctx = Ctx {
            session_id: "test".into(),
            generation_id: 0,
            deadline: tokio::time::Instant::now() + std::time::Duration::from_secs(5),
            cancellation_token: Default::default(),
        };
        let mut events = speech.open(ctx, rx.boxed());
        tx.unbounded_send(vec![2000; 3200]).unwrap();
        for expected in [
            SpeechEvent::SpeechStarted,
            SpeechEvent::Partial("hi".into()),
            SpeechEvent::Partial("hi there".into()),
        ] {
            assert_eq!(events.next().await.unwrap().unwrap(), expected);
        }
        drop(tx);
        assert_eq!(
            events.next().await.unwrap().unwrap(),
            SpeechEvent::Final("Hi there!".into())
        );
        assert_eq!(
            events.next().await.unwrap().unwrap(),
            SpeechEvent::SpeechEnded
        );
        assert!(events.next().await.is_none());
        server.await.unwrap();
    }
}
