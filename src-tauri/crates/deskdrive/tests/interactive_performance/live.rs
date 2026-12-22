use super::*;
use deskdrive::models::{LiveCheckpoint, ModelError, brain};
use futures::{SinkExt, StreamExt, channel::mpsc};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};

type Socket = WebSocketStream<TcpStream>;

#[tokio::test]
async fn separate_gemini_speech_interrupts_before_handshake_and_keeps_audio() {
    use deskdrive::models::{SpeechEvent, speech};
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let model =
        speech::build(&fixture::profile("gemini-live", Some(url)), Some("fixture")).unwrap();
    let (tx, rx) = mpsc::unbounded();
    let mut events = model.open(fixture::ctx(), rx.boxed());
    for _ in 0..6 {
        tx.unbounded_send(vec![2048; 160]).unwrap();
    }
    assert_eq!(
        events.next().await.unwrap().unwrap(),
        SpeechEvent::SpeechStarted
    );
    let server = async {
        let mut ws = accept_async(listener.accept().await.unwrap().0)
            .await
            .unwrap();
        let setup = receive(&mut ws).await;
        assert!(setup["setup"]["tools"].is_null());
        send(&mut ws, json!({"setupComplete":{}})).await;
        for _ in 0..6 {
            let packet = receive(&mut ws).await;
            assert!(packet["realtimeInput"]["audio"]["data"].is_string());
        }
        send(
            &mut ws,
            json!({"serverContent":{"inputTranscription":{"text":"wait"},"turnComplete":true}}),
        )
        .await;
    };
    let client = async {
        for expected in [
            SpeechEvent::Partial("wait".into()),
            SpeechEvent::Final("wait".into()),
            SpeechEvent::SpeechEnded,
        ] {
            assert_eq!(events.next().await.unwrap().unwrap(), expected);
        }
    };
    tokio::time::timeout(Duration::from_secs(6), async {
        tokio::join!(server, client)
    })
    .await
    .unwrap();
}

async fn receive(ws: &mut Socket) -> Value {
    let msg = ws.next().await.unwrap().unwrap();
    serde_json::from_slice(&msg.into_data()).unwrap()
}

async fn send(ws: &mut Socket, value: Value) {
    ws.send(Message::text(value.to_string())).await.unwrap();
}

async fn handshake(listener: &TcpListener, expected: Value) -> Socket {
    let mut ws = accept_async(listener.accept().await.unwrap().0)
        .await
        .unwrap();
    assert_eq!(
        receive(&mut ws).await["setup"]["sessionResumption"],
        expected
    );
    send(&mut ws, json!({"setupComplete":{}})).await;
    ws
}

#[tokio::test]
async fn checkpoint_reconnect_requires_a_new_utterance_and_view() {
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let profile = fixture::profile("gemini-live", Some(url));
    let model = brain::build(&profile, Some("fixture")).unwrap();
    for fresh in [false, true] {
        let slot = LiveCheckpoint::default();
        let server = async {
            let mut ws = handshake(&listener, json!({})).await;
            send(
                &mut ws,
                json!({"sessionResumptionUpdate":{"resumable":true,"newHandle":"checkpoint"}}),
            )
            .await;
            send(&mut ws, json!({"serverContent":{"turnComplete":true}})).await;
            let mut ws = handshake(&listener, json!({"handle":"checkpoint"})).await;
            if fresh {
                assert!(receive(&mut ws).await["realtimeInput"]["audio"].is_object());
                assert!(receive(&mut ws).await["realtimeInput"]["video"].is_object());
                send(
                    &mut ws,
                    json!({"serverContent":{"inputTranscription":{"text":"inspect"}}}),
                )
                .await;
            }
            send(
                &mut ws,
                json!({"toolCall":{"functionCalls":[{"id":"one","name":"inspect","args":{}}]}}),
            )
            .await;
        };
        let client = async {
            let mut first = model.open_live(
                fixture::ctx(),
                futures::stream::pending().boxed(),
                slot.clone(),
            );
            assert_eq!(first.next().await.unwrap().unwrap(), BrainEvent::Finished);
            drop(first);
            let (tx, rx) = mpsc::unbounded();
            let mut ctx = fixture::ctx();
            ctx.generation_id += 1;
            let mut second = model.open_live(ctx, rx.boxed(), slot);
            if fresh {
                tx.unbounded_send(BrainInput::Audio(vec![2048; 960]))
                    .unwrap();
                tx.unbounded_send(BrainInput::Observation {
                    observation: fixture::observation(12),
                    scene_revision: 8,
                })
                .unwrap();
            }
            if fresh {
                assert_eq!(
                    second.next().await.unwrap().unwrap(),
                    BrainEvent::LiveTranscript { text: "inspect".into(), finished: false }
                );
            }
            let event = second.next().await.unwrap();
            if fresh {
                let BrainEvent::Update { envelope, .. } = event.unwrap() else {
                    panic!("expected fresh tool call");
                };
                assert_eq!(envelope.observation_id, Some(12));
                assert_eq!(envelope.generation_id, 4);
            } else {
                assert!(matches!(event, Err(ModelError::Protocol(_))));
            }
        };
        tokio::time::timeout(Duration::from_secs(6), async {
            tokio::join!(server, client)
        })
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn repeated_view_skips_one_wire_frame_but_changed_scene_sends_again() {
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    performance::reset();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let profile = fixture::profile("gemini-live", Some(url));
    let model = brain::build(&profile, Some("fixture")).unwrap();
    let (tx, rx) = mpsc::unbounded();
    let mut events = model.open_live(fixture::ctx(), rx.boxed(), Default::default());
    let first = fixture::observation(1);
    let push = |id, revision| {
        let mut observation = first.clone();
        observation.observation_id = id;
        observation.captured_at = tokio::time::Instant::now();
        tx.unbounded_send(BrainInput::Observation {
            observation,
            scene_revision: revision,
        })
        .unwrap();
    };
    let server = async {
        let mut ws = handshake(&listener, json!({})).await;
        push(1, 1);
        assert!(receive(&mut ws).await["realtimeInput"]["video"].is_object());
        push(2, 1);
        until(|| performance::report().counters.get("Live frame skipped") == Some(&1)).await;
        tx.unbounded_send(BrainInput::Audio(vec![2048; 160]))
            .unwrap();
        assert!(receive(&mut ws).await["realtimeInput"]["audio"].is_object());
        push(3, 2);
        assert!(receive(&mut ws).await["realtimeInput"]["video"].is_object());
        send(&mut ws, json!({"serverContent":{"turnComplete":true}})).await;
    };
    let client = async {
        assert_eq!(events.next().await.unwrap().unwrap(), BrainEvent::Finished);
    };
    tokio::time::timeout(Duration::from_secs(6), async {
        tokio::join!(server, client)
    })
    .await
    .unwrap();
}
