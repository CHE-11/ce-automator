use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use deskdrive::{
    desktop::{MonitorInfo, Observation, Rect, WindowInfo},
    models::{Target, brain},
};
use futures::{SinkExt, StreamExt, channel::mpsc};
use image::{Rgba, RgbaImage};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::{accept_async, tungstenite::Message};

fn desktop() -> Observation {
    let mut o = fixture::observation(42);
    let displays = [
        (-1280, 0, 1280, 720),
        (0, 0, 1152, 648),
        (-400, 720, 768, 576),
    ];
    o.bounds = Rect {
        x: -1280,
        y: 0,
        width: 2432,
        height: 1296,
    };
    let mut frame = RgbaImage::new(o.bounds.width, o.bounds.height);
    for (index, (x, y, width, height)) in displays.into_iter().enumerate() {
        let bounds = Rect {
            x,
            y,
            width,
            height,
        };
        o.monitors.push(MonitorInfo {
            id: index.to_string(),
            bounds,
            primary: index == 0,
            scale_factor: 1.0 + index as f64 * 0.25,
        });
        let mut color = [0, 0, 0, 255];
        color[index] = 255;
        let image = RgbaImage::from_pixel(width, height, Rgba(color));
        image::imageops::replace(&mut frame, &image, i64::from(x - o.bounds.x), i64::from(y));
    }
    o.frame = Arc::new(frame);
    o.active_window = Some(WindowInfo {
        id: "app".into(),
        title: String::new(),
        app: None,
        bounds: Some(o.monitors[1].bounds),
    });
    o
}

fn assert_screen(data: &Value, index: usize, size: (u32, u32)) {
    let bytes = STANDARD.decode(data.as_str().unwrap()).unwrap();
    let image = image::load_from_memory(&bytes).unwrap().into_rgb8();
    assert_eq!(image.dimensions(), size);
    assert!(image.get_pixel(size.0 / 2, size.1 / 2)[index] > 245);
}

#[tokio::test]
async fn chat_sends_all_monitors_and_maps_drag_between_screens() {
    let _guard = SESSION.lock().await;
    for resolution in [0, 768] {
        performance::Preferences {
            resolution,
            ..Default::default()
        }
        .apply();
        let drag = json!({"function":{"name":"drag","arguments":{
            "from":{"point":{"monitor":1, "x":0, "y":0}},
            "to":{"point":{"monitor":3, "x":1, "y":1}}
        }}});
        let (url, server) =
            fixture::http(vec![json!({"message":{"tool_calls":[drag]},"done":true})]).await;
        let model = brain::build(&fixture::profile("ollama", Some(url)), None).unwrap();
        let observation = desktop();
        let bounds = observation.bounds;
        let input = futures::stream::iter([
            BrainInput::Text("drag".into()),
            BrainInput::Observation {
                observation,
                scene_revision: 2,
            },
        ]);
        let mut events = model.open(fixture::ctx(), input.boxed());
        let event = events.next().await.unwrap().unwrap();
        let BrainEvent::Update {
            envelope,
            update:
                Update::Ready(Action::Drag {
                    from: Target::Point(from),
                    to: Target::Point(to),
                }),
        } = event
        else {
            panic!("missing drag")
        };
        assert_eq!(envelope.observation_id, Some(42));
        assert_eq!(from.to_pixel(bounds).unwrap(), (-1280, 0));
        assert_eq!(to.to_pixel(bounds).unwrap(), (367, 1295));
        let requests = server.await.unwrap();
        let images = requests[0].body["messages"][0]["images"]
            .as_array()
            .unwrap();
        assert_eq!(images.len(), 3);
        assert_screen(
            &images[0],
            0,
            if resolution == 0 {
                (1280, 720)
            } else {
                (768, 432)
            },
        );
        assert_screen(
            &images[1],
            1,
            if resolution == 0 {
                (1152, 648)
            } else {
                (768, 432)
            },
        );
        assert_screen(&images[2], 2, (768, 576));
    }
}

#[tokio::test]
async fn responses_replaces_the_monitor_set_with_only_the_selected_region() {
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    let (url, server) = fixture::http(vec![json!({"type":"response.completed"}); 2]).await;
    let model = brain::build(&fixture::profile("openai-responses", Some(url)), None).unwrap();
    let full = desktop();
    let mut crop = full.clone();
    crop.observation_id += 1;
    crop.bounds = Rect {
        x: -750,
        y: 40,
        width: 1664,
        height: 540,
    };
    crop.frame = Arc::new(RgbaImage::from_pixel(1664, 540, Rgba([0, 0, 255, 255])));
    for observation in [full, crop] {
        let input = futures::stream::iter([
            BrainInput::Text("Inspect".into()),
            BrainInput::Observation {
                observation,
                scene_revision: 0,
            },
        ]);
        let mut events = model.open(fixture::ctx(), input.boxed());
        assert_eq!(events.next().await.unwrap().unwrap(), BrainEvent::Finished);
    }
    let requests = server.await.unwrap();
    let images = |req: &fixture::Request| {
        req.body["input"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|item| item["content"].as_array().unwrap())
            .filter_map(|part| part["image_url"].as_str())
            .map(|url| Value::from(url.strip_prefix("data:image/jpeg;base64,").unwrap()))
            .collect::<Vec<_>>()
    };
    assert_eq!(images(&requests[0]).len(), 3);
    let current = images(&requests[1]);
    assert_eq!(current.len(), 1);
    assert_screen(&current[0], 2, (1664, 540));
}

#[tokio::test]
async fn context_is_role_ordered_once_and_unnumbered_sources_hide_monitor() {
    use deskdrive::desktop::CaptureSource;
    use deskdrive::models::{ConversationContext, HistoryTurn};
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    for adapter in [
        "ollama",
        "openai-responses",
        "openai-compat",
        "deepseek-chat",
        "anthropic",
    ] {
        let response = match adapter {
            "ollama" => json!({"message":{"role":"assistant","content":"OK"},"done":true}),
            "openai-responses" => json!({"type":"response.completed"}),
            "anthropic" => json!({"type":"message_stop"}),
            _ => {
                json!({"choices":[{"message":{"role":"assistant","content":"OK"},"finish_reason":"stop"}]})
            }
        };
        let (url, server) = fixture::http(vec![response]).await;
        let model = brain::build(&fixture::profile(adapter, Some(url)), None).unwrap();
        let mut o = fixture::observation(99);
        o.source = CaptureSource::Window;
        let context = ConversationContext::new(
            Some(&o),
            vec![HistoryTurn {
                user: "old instruction".into(),
                assistant: "old reply".into(),
                status: "verified".into(),
            }],
        );
        let input = futures::stream::iter([
            BrainInput::Text("new question".into()),
            BrainInput::Observation {
                observation: o,
                scene_revision: 7,
            },
        ]);
        let mut events = model.open_session(fixture::ctx(), input.boxed(), None, context);
        loop {
            match events.next().await.unwrap().unwrap() {
                BrainEvent::Finished => break,
                BrainEvent::TextDelta(_) => (),
                _ => panic!("unexpected execution for {adapter}"),
            }
        }
        let requests = server.await.unwrap();
        let body = &requests[0].body;
        let history = if adapter == "openai-responses" {
            &body["input"]
        } else {
            &body["messages"]
        };
        let messages = history.as_array().unwrap();
        let prior = messages
            .iter()
            .position(|m| m.to_string().contains("old instruction"))
            .unwrap();
        assert_eq!(messages[prior]["role"], "user");
        assert_eq!(messages[prior + 1]["role"], "assistant");
        assert_eq!(messages[prior + 2]["role"], "user");
        for text in ["old instruction", "old reply", "new question"] {
            assert_eq!(history.to_string().matches(text).count(), 1, "{adapter}");
        }
        assert!(!body["tools"].to_string().contains("\"monitor\""));
    }
}

#[tokio::test]
async fn managed_live_refreshes_stale_speech_and_recovers_before_follow_up() {
    use deskdrive::{
        control::{ResultMsg, Timings},
        desktop::Receipt,
        models::{ConversationContext, HistoryTurn},
    };
    use tokio::time::Instant;
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    for correct in [true, false] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let model =
            brain::build(&fixture::profile("gemini-live", Some(url)), Some("fixture")).unwrap();
        let (tx, rx) = mpsc::unbounded();
        let frame = |id| {
            let mut o = fixture::observation(id);
            o.monitors = vec![MonitorInfo {
                id: "primary".into(),
                bounds: o.bounds,
                primary: true,
                scale_factor: 1.0,
            }];
            o
        };
        let mut first = frame(42);
        first.captured_at -= Duration::from_millis(6800);
        let mut ctx = fixture::ctx();
        ctx.deadline += Duration::from_secs(10);
        let context = ConversationContext::new(
            Some(&first),
            vec![HistoryTurn {
                user: "Prior dictation".into(),
                assistant: "Previous answer".into(),
                status: "verified".into(),
            }],
        );
        let mut events = model.open_session(ctx, rx.boxed(), None, context);
        let server = async {
            let socket = accept_async(listener.accept().await.unwrap().0)
                .await
                .unwrap();
            let (mut out, incoming) = socket.split();
            let mut input = incoming
                .map(|msg| serde_json::from_slice::<Value>(&msg.unwrap().into_data()).unwrap());
            let setup = input.next().await.unwrap();
            assert_eq!(setup.to_string().matches("Prior dictation").count(), 1);
            assert!(!setup["setup"]["tools"].to_string().contains("\"monitor\""));
            out.send(Message::text(json!({"setupComplete":{}}).to_string()))
                .await
                .unwrap();
            tx.unbounded_send(BrainInput::Observation {
                observation: first,
                scene_revision: 3,
            })
            .unwrap();
            assert!(input.next().await.unwrap()["realtimeInput"]["video"].is_object());
            out.send(Message::text(
                json!({"serverContent":{"inputTranscription":{"text":"click the editor"}}})
                    .to_string(),
            ))
            .await
            .unwrap();
            out.send(Message::text(
                json!({"voiceActivity":{"type":"ACTIVITY_END"}}).to_string(),
            ))
            .await
            .unwrap();
            let call = |id, monitor| {
                Message::text(json!({"toolCall":{"functionCalls":[{
                "id":id,"name":"click","args":{"target":{"point":{"monitor":monitor,"x":0.35,"y":0.35}}}
            }]}}).to_string())
            };
            for (i, id) in ["first", "second"].into_iter().enumerate() {
                out.send(call(id, 2)).await.unwrap();
                out.send(Message::text(
                    json!({"serverContent":{"turnComplete":true}}).to_string(),
                ))
                .await
                .unwrap();
                assert!(input.next().await.unwrap()["realtimeInput"]["video"].is_object());
                let feedback = input.next().await.unwrap();
                let reply = &feedback["toolResponse"]["functionResponses"][0];
                assert_eq!(reply["id"], id);
                assert_eq!(reply["response"]["executed"], false);
                assert_eq!(reply["response"]["refreshed"], true);
                assert_eq!(reply["response"]["retry"], i + 1);
                if correct {
                    out.send(Message::text(json!({"toolCall":{"functionCalls":[{"id":"unsafe","name":"text","args":{"text":"too soon"}}]}}).to_string())).await.unwrap();
                    let rejected = input.next().await.unwrap();
                    assert_eq!(
                        rejected["toolResponse"]["functionResponses"][0]["response"]["executed"],
                        false
                    );
                    break;
                }
            }
            out.send(call("last", if correct { 1 } else { 2 }))
                .await
                .unwrap();
            if !correct {
                let result = input.next().await.unwrap();
                assert_eq!(
                    result["toolResponse"]["functionResponses"][0]["response"]["executed"],
                    false
                );
                out.send(Message::text(
                    json!({"serverContent":{"turnComplete":true}}).to_string(),
                ))
                .await
                .unwrap();
            }
        };
        let client = async {
            assert!(matches!(
                events.next().await.unwrap().unwrap(),
                BrainEvent::LiveTranscript { .. }
            ));
            assert!(matches!(
                events.next().await.unwrap().unwrap(),
                BrainEvent::RefreshScreen
            ));
            let mut refreshed = 0;
            while let Some(event) = events.next().await {
                match event.unwrap() {
                    BrainEvent::Activity(_) | BrainEvent::TextDelta(_) => (),
                    BrainEvent::Update {
                        envelope,
                        update: Update::Ready(Action::Inspect { target: None }),
                    } => {
                        refreshed += 1;
                        let now = Instant::now();
                        let observation_id = 42 + refreshed;
                        let result = ResultMsg::Executed {
                            receipt: Receipt {
                                observation_id,
                                started_at: now,
                                completed_at: now,
                            },
                            timings: Timings {
                                queued: Duration::ZERO,
                                grounding: None,
                                execution: Duration::ZERO,
                            },
                        };
                        tx.unbounded_send(BrainInput::ToolResult {
                            command_id: envelope.command_id,
                            result,
                        })
                        .unwrap();
                        tx.unbounded_send(BrainInput::Observation {
                            observation: frame(observation_id),
                            scene_revision: 3,
                        })
                        .unwrap();
                    }
                    BrainEvent::Update {
                        envelope,
                        update: Update::Ready(Action::Click { .. }),
                    } => {
                        assert!(correct);
                        assert_eq!(refreshed, 1);
                        assert_eq!(envelope.observation_id, Some(43));
                        assert_eq!(envelope.command_id, "last");
                        return;
                    }
                    BrainEvent::Finished => {
                        assert!(!correct);
                        assert_eq!(refreshed, 2);
                        return;
                    }
                    _ => panic!("unexpected desktop action"),
                }
            }
            panic!("premature EOF");
        };
        tokio::time::timeout(Duration::from_secs(12), async {
            tokio::join!(server, client)
        })
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn live_redundant_monitor_one_requires_a_real_single_display() {
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let model = brain::build(&fixture::profile("gemini-live", Some(url)), Some("fixture")).unwrap();
    let (tx, rx) = mpsc::unbounded();
    let mut events = model.open(fixture::ctx(), rx.boxed());
    let mut o = fixture::observation(42);
    o.monitors = vec![MonitorInfo {
        id: "primary".into(),
        bounds: o.bounds,
        primary: true,
        scale_factor: 1.0,
    }];
    let server = async {
        let socket = accept_async(listener.accept().await.unwrap().0)
            .await
            .unwrap();
        let (mut out, incoming) = socket.split();
        let mut input =
            incoming.map(|msg| serde_json::from_slice::<Value>(&msg.unwrap().into_data()).unwrap());
        assert!(input.next().await.unwrap()["setup"].is_object());
        out.send(Message::text(json!({"setupComplete":{}}).to_string()))
            .await
            .unwrap();
        tx.unbounded_send(BrainInput::Observation {
            observation: o,
            scene_revision: 3,
        })
        .unwrap();
        assert!(input.next().await.unwrap()["realtimeInput"]["video"].is_object());
        let call = |id, monitor| {
            Message::text(json!({"toolCall":{"functionCalls":[{
            "id":id,"name":"click","args":{"target":{"point":{"monitor":monitor,"x":0.35,"y":0.35}}}
        }]}}).to_string())
        };
        out.send(call("wrong", 2)).await.unwrap();
        assert!(input.next().await.unwrap()["toolResponse"]["functionResponses"][0]["response"]["error"].is_string());
        out.send(call("corrected", 1)).await.unwrap();
    };
    let client = async {
        let BrainEvent::Update {
            envelope,
            update:
                Update::Ready(Action::Click {
                    target: Target::Point(p),
                    ..
                }),
        } = events.next().await.unwrap().unwrap()
        else {
            panic!("missing click")
        };
        assert_eq!(envelope.command_id, "corrected");
        assert_eq!(envelope.observation_id, Some(42));
        assert_eq!((p.x, p.y), (0.35, 0.35));
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(server, client)
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn live_rotates_one_capture_while_audio_flows_and_only_targets_sent_monitors() {
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let model = brain::build(&fixture::profile("gemini-live", Some(url)), Some("fixture")).unwrap();
    let (tx, rx) = mpsc::unbounded();
    let mut ctx = fixture::ctx();
    ctx.deadline += Duration::from_secs(15);
    let mut events = model.open(ctx, rx.boxed());
    let observation = desktop();
    let bounds = observation.bounds;
    let server = async {
        let socket = accept_async(listener.accept().await.unwrap().0)
            .await
            .unwrap();
        let (mut out, incoming) = socket.split();
        let mut input =
            incoming.map(|msg| serde_json::from_slice::<Value>(&msg.unwrap().into_data()).unwrap());
        let setup = input.next().await.unwrap();
        assert!(setup["setup"]["tools"].is_array());
        out.send(Message::text(json!({"setupComplete":{}}).to_string()))
            .await
            .unwrap();
        tx.unbounded_send(BrainInput::Observation {
            observation,
            scene_revision: 3,
        })
        .unwrap();
        let call = |id, number| {
            Message::text(json!({"toolCall":{"functionCalls":[{
            "id":id,"name":"click","args":{"target":{"point":{"monitor":number,"x":1,"y":0}}}
        }]}}).to_string())
        };
        let frame = input.next().await.unwrap();
        let start = tokio::time::Instant::now();
        assert_screen(&frame["realtimeInput"]["video"]["data"], 1, (1152, 648));
        tx.unbounded_send(BrainInput::Audio(vec![1400; 160]))
            .unwrap();
        assert!(input.next().await.unwrap()["realtimeInput"]["audio"].is_object());
        out.send(call("unseen", 1)).await.unwrap();
        assert!(input.next().await.unwrap()["toolResponse"]["functionResponses"][0]["response"]["error"].is_string());
        for (index, size) in [(2, (768, 576)), (0, (1280, 720))] {
            let frame = input.next().await.unwrap();
            assert_screen(&frame["realtimeInput"]["video"]["data"], index, size);
        }
        assert!(start.elapsed() >= Duration::from_millis(1900));
        out.send(call("earlier", 2)).await.unwrap();
    };
    let client = async {
        let BrainEvent::Update {
            envelope,
            update:
                Update::Ready(Action::Click {
                    target: Target::Point(point),
                    ..
                }),
        } = events.next().await.unwrap().unwrap()
        else {
            panic!("missing click")
        };
        assert_eq!(envelope.command_id, "earlier");
        assert_eq!(envelope.observation_id, Some(42));
        assert_eq!(envelope.scene_revision, 3);
        assert_eq!(point.to_pixel(bounds).unwrap(), (1151, 0));
    };
    tokio::time::timeout(Duration::from_secs(20), async {
        tokio::join!(server, client)
    })
    .await
    .unwrap();
}
