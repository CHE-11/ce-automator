use super::*;
use deskdrive::models::{LiveCheckpoint, ModelError, brain};
use futures::{SinkExt, StreamExt, channel::mpsc};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};

type Socket = WebSocketStream<TcpStream>;

#[tokio::test]
async fn push_to_talk_transcript_keeps_the_delivered_click_frame() {
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let profile = fixture::profile("gemini-live", Some(url));
    let model = brain::build(&profile, Some("fixture")).unwrap();
    for (push_to_talk, named_tab) in [(true, false), (false, false), (true, true)] {
        let (tx, rx) = mpsc::unbounded();
        let mut observation = fixture::observation(2);
        let bounds = if named_tab {
            deskdrive::desktop::Rect {
                x: 0,
                y: 0,
                width: 2560,
                height: 1080,
            }
        } else {
            deskdrive::desktop::Rect {
                x: 1044,
                y: 0,
                width: 1516,
                height: 1039,
            }
        };
        observation.bounds = bounds;
        observation.frame = Arc::new(image::RgbaImage::new(bounds.width, bounds.height));
        observation.captured_at -= Duration::from_secs(2);
        let context = deskdrive::models::ConversationContext::new(Some(&observation), vec![]);
        let mut events = model.open_session(
            fixture::ctx(),
            rx.boxed(),
            Some(Default::default()),
            context,
        );
        tx.unbounded_send(BrainInput::Audio(vec![2048; 1600]))
            .unwrap();
        tx.unbounded_send(BrainInput::Observation {
            observation,
            scene_revision: 2,
        })
        .unwrap();
        if push_to_talk {
            tx.unbounded_send(BrainInput::AudioEnd).unwrap();
        }
        let server = async {
            let mut ws = handshake(&listener, json!({})).await;
            let mut audio = false;
            let mut video = false;
            let mut ended = false;
            while !audio || !video || (push_to_talk && !ended) {
                let packet = receive(&mut ws).await;
                let input = &packet["realtimeInput"];
                // Buffered speech can trigger a reply through VAD even before AudioEnd.
                if push_to_talk && !video {
                    assert!(
                        input["video"].is_object(),
                        "release screenshot must precede speech"
                    );
                }
                if !push_to_talk && !audio {
                    assert!(
                        input["audio"].is_object(),
                        "continuous microphone must not wait"
                    );
                }
                audio |= input["audio"].is_object();
                video |= input["video"].is_object();
                ended |= input["audioStreamEnd"] == true;
            }
            send(
                &mut ws,
                json!({"serverContent":{"inputTranscription":{
                    "text":if named_tab {"How about clicking the Steps Recorder tab?"} else {"Click a new tab."}, "finished":true
                }}}),
            )
            .await;
            send(
                &mut ws,
                json!({"toolCall":{"functionCalls":[{
                    "name":"click","id":"tab","args":{"button":"left","count":1,
                    "target":if named_tab {json!({"label":"Steps Recorder","role":"tab"})} else {json!({"label":"New tab","role":"button"})}}
                }]}}),
            )
            .await;
        };
        let client = async {
            assert!(matches!(
                events.next().await.unwrap().unwrap(),
                BrainEvent::LiveTranscript { finished: true, .. }
            ));
            if !push_to_talk {
                assert_eq!(
                    events.next().await.unwrap().unwrap(),
                    BrainEvent::RefreshScreen
                );
            }
            let event = events.next().await.unwrap().unwrap();
            let BrainEvent::Update { envelope, update } = event else {
                panic!("expected click against the delivered view, got {event:?}");
            };
            assert_eq!(envelope.observation_id, Some(2));
            let Update::Ready(Action::Click {
                target: deskdrive::models::Target::Semantic(d),
                ..
            }) = update
            else {
                panic!("expected one semantic click");
            };
            assert_eq!(
                d.label,
                if named_tab {
                    "Steps Recorder"
                } else {
                    "New tab"
                }
            );
            assert!(d.point.is_none());
        };
        tokio::time::timeout(Duration::from_secs(6), async {
            tokio::join!(server, client)
        })
        .await
        .unwrap();
    }
}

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
        let vad = &setup["setup"]["realtimeInputConfig"]["automaticActivityDetection"];
        assert_eq!(vad["silenceDurationMs"], 800);
        assert_eq!(vad["prefixPaddingMs"], 300);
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
async fn gateway_sends_history_once_and_preserves_voice_transcript() {
    use deskdrive::models::{ConversationContext, HistoryTurn, aggregate};
    let _guard = SESSION.lock().await;
    let (url, server) = fixture::http(vec![
        json!({"type":"input_transcript","text":"What did I say?","finished":true}),
        json!({"type":"finished"}),
    ])
    .await;
    let profile = fixture::profile("aggregate", Some(url));
    let model = aggregate::build(&profile, Some("fixture")).unwrap().brain;
    let context = ConversationContext::new(
        None,
        vec![HistoryTurn {
            user: "remember the paragraph".into(),
            assistant: "Done".into(),
            status: "verified".into(),
        }],
    );
    let input =
        futures::stream::iter([BrainInput::Audio(vec![123]), BrainInput::Audio(vec![456])]).boxed();
    let mut events = model.open_session(fixture::ctx(), input, None, context);
    assert_eq!(
        events.next().await.unwrap().unwrap(),
        BrainEvent::LiveTranscript {
            text: "What did I say?".into(),
            finished: true
        }
    );
    assert_eq!(events.next().await.unwrap().unwrap(), BrainEvent::Finished);
    let bodies = server.await.unwrap();
    assert!(
        bodies[0].body["conversation_context"]
            .as_str()
            .unwrap()
            .contains("remember the paragraph")
    );
    assert_eq!(bodies[0].body["input"]["type"], "audio");
    assert!(bodies[1].body.get("conversation_context").is_none());
}

#[tokio::test]
async fn rejected_resume_uses_one_copy_of_history_before_sending_new_input() {
    use deskdrive::models::{ConversationContext, HistoryTurn};
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let model = brain::build(&fixture::profile("gemini-live", Some(url)), Some("fixture")).unwrap();
    let checkpoint = LiveCheckpoint::default();
    let server = async {
        let mut ws = handshake(&listener, json!({})).await;
        send(
            &mut ws,
            json!({"sessionResumptionUpdate":{"resumable":true,"newHandle":"fixture-id"}}),
        )
        .await;
        send(&mut ws, json!({"serverContent":{"turnComplete":true}})).await;
        let mut rejected = accept_async(listener.accept().await.unwrap().0)
            .await
            .unwrap();
        let setup = receive(&mut rejected).await;
        assert_eq!(setup["setup"]["sessionResumption"]["handle"], "fixture-id");
        assert!(!setup.to_string().contains("previous paragraph"));
        send(&mut rejected, json!({"error":{"code":400}})).await;
        let mut fresh = accept_async(listener.accept().await.unwrap().0)
            .await
            .unwrap();
        let setup = receive(&mut fresh).await;
        assert_eq!(setup["setup"]["sessionResumption"], json!({}));
        assert_eq!(setup.to_string().matches("previous paragraph").count(), 1);
        send(&mut fresh, json!({"setupComplete":{}})).await;
        assert_eq!(
            receive(&mut fresh).await["realtimeInput"]["text"],
            "What did I ask?"
        );
        send(&mut fresh,json!({"serverContent":{"outputTranscription":{"text":"The paragraph."},"turnComplete":true}})).await;
    };
    let client = async {
        let mut first = model.open_live(
            fixture::ctx(),
            futures::stream::pending().boxed(),
            checkpoint.clone(),
        );
        assert_eq!(first.next().await.unwrap().unwrap(), BrainEvent::Finished);
        drop(first);
        let context = ConversationContext::new(
            Some(&fixture::observation(1)),
            vec![HistoryTurn {
                user: "previous paragraph".into(),
                assistant: "OK".into(),
                status: "verified".into(),
            }],
        );
        let input = futures::stream::iter([BrainInput::Text("What did I ask?".into())]).boxed();
        let mut next = model.open_session(fixture::ctx(), input, Some(checkpoint), context);
        assert_eq!(
            next.next().await.unwrap().unwrap(),
            BrainEvent::TextDelta("The paragraph.".into())
        );
        assert_eq!(next.next().await.unwrap().unwrap(), BrainEvent::Finished);
    };
    tokio::time::timeout(Duration::from_secs(6), async {
        tokio::join!(server, client)
    })
    .await
    .unwrap();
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
                    BrainEvent::LiveTranscript {
                        text: "inspect".into(),
                        finished: false
                    }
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
