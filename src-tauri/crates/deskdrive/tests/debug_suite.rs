//! Isolated process because the Windows UI owns one foreground session.
#[path = "control_support.rs"]
pub mod support;
use deskdrive::{
    control::*,
    debug,
    models::{BrainEvent, ModelCapabilities},
};
use std::{sync::Arc, time::Duration};

#[path = "models_motor_fixtures.rs"]
pub mod fixture;
#[tokio::test]
async fn timing_samples_work_without_media_recording() {
    let _guard = SESSION.lock().await;
    debug::configure(false, 50, 128);
    deskdrive::performance::reset();
    for ms in 1..=100 {
        debug::time("test sample", Duration::from_millis(ms));
    }
    let report = deskdrive::performance::report();
    let (_, values) = report
        .rows
        .iter()
        .find(|(name, _)| *name == "test sample")
        .unwrap();
    assert_eq!(values.map(|d| d.as_millis()), [100, 50, 95]);
    assert!(debug::snapshot().iter().all(|r| r.kind != "test sample"));
}

static SESSION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn live_checkpoints_never_appear_in_recordings() {
    let _guard = SESSION.lock().await;
    debug::configure(true, 50, 128);
    debug::clear();
    debug::request(
        "WebSocket",
        &serde_json::json!({"setup":{"sessionResumption":{"handle":"old-private"}}}),
    );
    debug::response(&serde_json::json!({"sessionResumptionUpdate":{"newHandle":"new-private"}}));
    let rows = debug::snapshot();
    debug::configure(false, 50, 128);
    debug::clear();
    for kind in ["Request", "Provider response"] {
        let row = rows.iter().find(|row| row.kind == kind).unwrap();
        assert!(row.text.contains("[redacted]"));
        assert!(!row.text.contains("-private"));
    }
}

#[tokio::test]
async fn model_rejections_keep_the_body_in_debug_and_a_short_console_error() {
    use deskdrive::models::{BrainInput, ModelError, brain};
    use futures::{StreamExt, TryStreamExt, stream};
    use tokio::{io::AsyncWriteExt, net::TcpListener};

    let _guard = SESSION.lock().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
    let mut config = fixture::profile("openai-compat", Some(endpoint));
    config.model = Some("luna-fixture".into());
    let model = brain::build(&config, Some("private-fixture-key")).unwrap();
    let json = serde_json::json!({
        "error": {
            "message": "Unsupported parameter for this model",
            "type": "invalid_request_error",
            "param": "tools[0].function",
            "code": null,
            "echo": "private-fixture-key",
            "api_key": "hidden-value"
        }
    });
    for (status, mime, body, expected) in [
        (
            "400 Bad Request",
            "application/json",
            json.to_string(),
            "tools[0].function",
        ),
        (
            "400 Bad Request",
            "application/json",
            serde_json::json!({
                "padding":"x".repeat(5000),
                "error":{"message":"Details beyond four kilobytes"}
            })
            .to_string(),
            "Details beyond four kilobytes",
        ),
        (
            "502 Bad Gateway",
            "text/plain",
            "Upstream refused private-fixture-key".into(),
            "Upstream refused",
        ),
        (
            "400 Bad Request",
            "application/json",
            String::new(),
            "Empty response body",
        ),
        (
            "200 OK",
            "text/event-stream",
            format!("data: {json}\n\n"),
            "tools[0].function",
        ),
        (
            "200 OK",
            "text/event-stream",
            format!("data: {{\"type\":\"response.failed\",\"response\":{json}}}\n\n"),
            "tools[0].function",
        ),
    ] {
        debug::clear();
        debug::configure(true, 50, 1);
        debug::turn("show error");
        let server = async {
            let (mut socket, _) = listener.accept().await.unwrap();
            fixture::request(&mut socket).await;
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nX-Request-Id: req_example\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(reply.as_bytes()).await.unwrap();
        };
        let mut events = model.open(
            fixture::ctx(),
            stream::iter([BrainInput::Text("test".into())]).boxed(),
        );
        let ((), outcome) = tokio::join!(server, events.try_next());
        if status.starts_with("400") && expected == "tools[0].function" {
            assert!(
                matches!(outcome,Err(ModelError::Transport(s)) if s=="HTTP 400 (invalid_request_error)")
            );
        }
        let rows = debug::snapshot();
        let request = rows.iter().find(|e| e.kind == "Request").unwrap();
        let failure = rows.iter().find(|e| e.kind == "Provider error").unwrap();
        assert_eq!(failure.request, request.request);
        assert_eq!(failure.turn, request.turn);
        assert!(failure.model.contains("luna-fixture"));
        assert!(failure.text.contains(expected));
        if !status.starts_with("200") {
            assert!(failure.text.contains("req_example"));
        }
        assert!(
            rows.iter().all(
                |e| !e.text.contains("private-fixture-key") && !e.text.contains("hidden-value")
            )
        );
    }
    debug::configure(false, 50, 128);
    debug::clear();
}

#[tokio::test]
async fn recorded_grounding_matches_wire_and_retains_bounded_history() {
    use deskdrive::models::{MotorGoal, Target, motor};
    use futures::{StreamExt, TryStreamExt, stream};
    let _guard = SESSION.lock().await;
    debug::clear();
    debug::configure(true, 50, 1);
    debug::turn("find fixture");
    let o = fixture::observation(33);
    debug::capture(&o, Duration::ZERO);
    let (url, requests) = fixture::http(vec![
        serde_json::json!({"x":500,"y":500,"space":"norm1000"}),
    ])
    .await;
    let mut profile = fixture::profile("openai-grounding", Some(url));
    profile.model = Some("fixture-vision".into());
    let motor = motor::build(&profile, Some("fake-private-key")).unwrap();
    motor
        .run(
            fixture::ctx(),
            MotorGoal::Locate {
                query: Target::Query("fixture".into()),
            },
            stream::iter([o.clone()]).boxed(),
        )
        .try_collect::<Vec<_>>()
        .await
        .unwrap();
    let wire = requests.await.unwrap();
    let expected = wire[0].body["messages"][0]["content"][1]["image_url"]["url"]
        .as_str()
        .unwrap();
    let rows = debug::snapshot();
    assert!(rows.iter().all(|e| !e.text.contains("fake-private-key")));
    let sent = rows.iter().find(|e| e.kind == "Sent image").unwrap();
    assert!(matches!(&sent.media,Some(debug::Media::Encoded(s)) if s.as_ref()==expected));
    assert_eq!(sent.observation, 33);
    assert!(rows.iter().any(|e| e.kind == "Provider response"
        && e.request == sent.request
        && e.model == sent.model));
    let target = rows.iter().find_map(|e| e.target).unwrap();
    assert_eq!(target.0.to_pixel(o.bounds).unwrap(), (-100, 100));
    for _ in 0..1000 {
        debug::turn("load test");
        debug::capture(&o, Duration::ZERO);
        debug::audio("Voice", &[1; 512], 16000);
    }
    let rows = debug::snapshot();
    assert_eq!(rows.iter().filter(|e| e.kind == "You").count(), 50);
    let mut retained = 0;
    for row in &rows {
        match row.media.as_ref() {
            Some(debug::Media::Frame(f)) => retained += f.len(),
            Some(debug::Media::Audio(a, _)) => retained += a.len() * 2,
            _ => {}
        }
    }
    assert!(retained <= 1 << 20);
    assert!(
        rows.iter()
            .any(|e| matches!(e.media, Some(debug::Media::Expired)))
    );
    debug::configure(false, 50, 128);
    debug::clear();
}
#[tokio::test(start_paused = true)]
async fn live_view_sees_deltas_during_tool_and_preserves_history_across_settings() {
    let _guard = SESSION.lock().await;
    debug::configure(true, 50, 128);
    let io = Arc::new(support::Harness {
        capabilities: ModelCapabilities {
            speech_input: true,
            brain_audio_input: true,
            ..Default::default()
        },
        ..Default::default()
    });
    let control = io.start().await;
    control.command("inspect fixture".into()).await.unwrap();
    for _ in 0..100 {
        if io.brain_inputs.lock().unwrap().len() >= 2 {
            break;
        }
        tokio::task::yield_now().await;
    }
    let (_, brain) = io.brains.lock().unwrap()[0].clone();
    let mut events = control.events().await.unwrap();
    brain
        .unbounded_send(BrainEvent::Update {
            envelope: support::envelope(&control.status().await.unwrap()),
            update: Update::Ready(Action::Wait(Duration::from_secs(1))),
        })
        .unwrap();
    for s in ["early ", "reply"] {
        brain
            .unbounded_send(BrainEvent::TextDelta(s.into()))
            .unwrap();
    }
    for _ in 0..30 {
        tokio::task::yield_now().await;
    }
    assert!(events.try_recv().is_err());
    assert!(
        debug::snapshot()
            .iter()
            .any(|e| e.kind == "Assistant" && *e.text == "early reply")
    );
    tokio::time::advance(Duration::from_secs(1)).await;
    for s in ["early ", "reply"] {
        assert!(matches!(events.recv().await,Ok(SessionEvent::Text(t)) if t==s));
    }
    io.hud.push(deskdrive::overlay::OverlayEvent::PauseClicked);
    for _ in 0..100 {
        if control.status().await.unwrap().state == SessionState::Paused {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(control.status().await.unwrap().state, SessionState::Paused);
    #[cfg(windows)]
    {
        control.open_settings().await.unwrap();
        control.close_settings(None, false).await.unwrap();
    }
    let rows = debug::snapshot();
    assert_eq!(rows.iter().filter(|e| e.kind == "Assistant").count(), 1);
    assert!(rows.iter().any(|e| e.kind == "Interrupted"));
    assert!(
        rows.iter()
            .any(|e| e.kind == "Capture" && e.media.is_some())
    );
    control.stop().await.unwrap();
    debug::clear();
    debug::configure(false, 50, 128);
}
