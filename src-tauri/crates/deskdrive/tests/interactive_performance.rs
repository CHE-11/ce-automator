//! This process owns its interactive preferences. Other suites keep library defaults.
#[path = "interactive_performance/displays.rs"]
mod displays;
#[path = "models_motor_fixtures.rs"]
pub mod fixture;
#[path = "interactive_performance/live.rs"]
mod live;
#[path = "control_support.rs"]
pub mod support;
use deskdrive::{
    control::{Action, Update},
    models::{BrainEvent, BrainInput, ModelCapabilities},
    performance,
};
use std::{sync::Arc, time::Duration};
static SESSION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
use support::{Harness, envelope};

#[tokio::test(start_paused = true)]
async fn delayed_point_click_rechecks_the_button_and_window_before_dispatch() {
    use deskdrive::{
        control::ResultMsg,
        desktop::{MouseButton, NormPoint, Primitive},
        models::Target,
        ui_copy::{ERR_CLICK_CONTEXT, ERR_CLICK_TARGET},
    };
    use std::sync::atomic::Ordering;

    let _guard = SESSION.lock().await;
    performance::Preferences {
        validate_clicks: true,
        ..Default::default()
    }
    .apply();
    for case in ["animation", "target", "focus", "wrong frame"] {
        let io = Arc::new(Harness::default());
        let control = io.start().await;
        control
            .command("Click the new tab button".into())
            .await
            .unwrap();
        until(|| !io.brains.lock().unwrap().is_empty()).await;
        let (_, brain) = io.brains.lock().unwrap()[0].clone();
        let mut header = envelope(&control.status().await.unwrap());
        let baseline = header.observation_id.unwrap();
        tokio::time::advance(Duration::from_millis(2075)).await;
        // Harness changes one pixel at (31,23) on a downscaled 64x48 frame.
        io.pixel.store(255, Ordering::Relaxed);
        let point = match case {
            "target" => NormPoint { x: 0.5, y: 0.5 },
            _ => NormPoint { x: 0.297, y: 0.098 },
        };
        if case == "focus" {
            io.window.store(8, Ordering::Relaxed);
        }
        if case == "wrong frame" {
            header.observation_id = Some(baseline - 1);
        }
        brain
            .unbounded_send(BrainEvent::Update {
                envelope: header,
                update: Update::Ready(Action::Click {
                    target: Target::Point(point),
                    button: MouseButton::Left,
                    count: 1,
                }),
            })
            .unwrap();
        // Let the simulated clock advance through post-click settling.
        tokio::time::timeout(Duration::from_secs(5), async {
            while !io
                .brain_inputs
                .lock()
                .unwrap()
                .iter()
                .any(|i| matches!(i, BrainInput::ToolResult { .. }))
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let inputs = io.brain_inputs.lock().unwrap().clone();
        let result = inputs
            .iter()
            .find_map(|i| match i {
                BrainInput::ToolResult { result, .. } => Some(result),
                _ => None,
            })
            .unwrap();
        let applied = io.applied.lock().unwrap().clone();
        if case == "animation" {
            assert!(
                matches!(applied.as_slice(), [(id, Primitive::Click { point: p, .. })]
                if *id == baseline + 1 && *p == point),
                "{applied:?}, {result:?}"
            );
        } else {
            assert!(applied.is_empty(), "{case}");
            match case {
                "focus" => assert_eq!(*result, ResultMsg::Failed(ERR_CLICK_CONTEXT.into())),
                "target" => assert_eq!(*result, ResultMsg::Failed(ERR_CLICK_TARGET.into())),
                _ => assert!(
                    matches!(result, ResultMsg::Nack { reason, .. } if reason == "Stale observation")
                ),
            }
        }
        control.stop().await.unwrap();
    }
}

#[tokio::test]
async fn ultrawide_click_rejects_changed_button_but_ignores_distant_animation() {
    use deskdrive::desktop::{
        DesktopBackend, DesktopError, FakeDesktop, MonitorInfo, MouseButton, NormPoint, Primitive,
        Rect,
    };
    let _guard = SESSION.lock().await;
    performance::Preferences {
        validate_clicks: true,
        ..Default::default()
    }
    .apply();
    let bounds = Rect {
        x: -2560,
        y: -40,
        width: 2560,
        height: 1080,
    };
    let desktop = FakeDesktop::with_monitors(vec![MonitorInfo {
        id: "wide".into(),
        bounds,
        scale_factor: 1.5,
        primary: true,
    }])
    .unwrap();
    let obs = desktop.observe(Default::default()).await.unwrap();
    let mut frame = (*obs.frame).clone();
    for y in 0..10 {
        for x in 2550..2560 {
            frame.put_pixel(x, y, image::Rgba([255, 0, 0, 255]));
        }
    }
    desktop.set_frame(frame).unwrap();
    for (x, y, stale) in [(-1, -40, true), (-2560, 1039, false)] {
        let point = NormPoint::from_pixel(bounds, x, y).unwrap();
        let click = Primitive::Click {
            point,
            button: MouseButton::Left,
            count: 1,
        };
        let result = desktop
            .apply(obs.observation_id, click, Default::default())
            .await;
        if stale {
            assert!(matches!(result, Err(DesktopError::StaleObservation(_))));
            assert!(desktop.recorded().is_empty());
        } else {
            result.unwrap();
            assert_eq!(desktop.recorded().len(), 1);
        }
        assert!(desktop.held_buttons().is_empty());
    }
}

fn duplex() -> Arc<Harness> {
    Arc::new(Harness {
        capabilities: ModelCapabilities {
            speech_input: true,
            brain_audio_input: true,
            ..Default::default()
        },
        ..Default::default()
    })
}

#[tokio::test]
async fn browser_search_batch_halves_loopback_requests_with_identical_inputs() {
    use deskdrive::{
        control::start_control,
        desktop::{FakeDesktop, MonitorInfo, Primitive, WindowInfo},
        models::{ModelBundle, brain},
    };
    use serde_json::json;
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    let steps = [
        json!({"function":{"name":"key","arguments":{"chord":["Ctrl","L"]}}}),
        json!({"function":{"name":"text","arguments":{"text":"Rust programming"}}}),
        json!({"function":{"name":"key","arguments":{"chord":["Enter"]}}}),
    ];
    for batch in [1, 3] {
        performance::reset();
        let mut replies: Vec<_> = steps
            .chunks(batch)
            .map(|calls| json!({"message":{"tool_calls":calls},"done":true}))
            .collect();
        replies.push(json!({"message":{"content":"Done"},"done":true}));
        let (url, server) = fixture::http(replies).await;
        let model = brain::build(&fixture::profile("ollama", Some(url)), None).unwrap();
        let bounds = fixture::observation(1).bounds;
        let desktop = Arc::new(
            FakeDesktop::with_monitors(vec![MonitorInfo {
                id: "display".into(),
                bounds,
                scale_factor: 1.5,
                primary: true,
            }])
            .unwrap(),
        );
        desktop.set_active_window(Some(WindowInfo {
            id: "test".into(),
            title: "New Tab - Google Chrome".into(),
            app: Some("Chrome".into()),
            bounds: Some(bounds),
        }));
        let io = Arc::new(Harness::default());
        let control = start_control(
            support::config(),
            desktop.clone(),
            io.clone(),
            None,
            ModelBundle {
                speech: io.clone(),
                brain: model,
                motor: io.clone(),
                verify: io.clone(),
                capabilities: Default::default(),
            },
        )
        .await
        .unwrap();
        control
            .command("Search for Rust programming".into())
            .await
            .unwrap();
        let requests = tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .unwrap()
            .unwrap();
        let expected = if batch == 1 { 4 } else { 2 };
        assert_eq!(requests.len(), expected);
        assert_eq!(performance::report().requests, expected as u64);
        assert_eq!(
            performance::report().counters["Chat requests with screen input"],
            expected as u64
        );
        let images = requests
            .iter()
            .flat_map(|r| r.body["messages"].as_array().unwrap())
            .filter_map(|m| m["images"].as_array())
            .map(Vec::len)
            .sum::<usize>();
        assert_eq!(images, expected);
        assert!(matches!(
            desktop.recorded().as_slice(),
            [Primitive::Key { chord }, Primitive::Text(text), Primitive::Key { chord: end }]
                if chord == &["Ctrl", "L"] && text == "Rust programming" && end == &["Enter"]
        ));
        println!("Browser fixture batch {batch}: {expected} requests and {images} images");
        control.stop().await.unwrap();
    }
}

#[tokio::test]
async fn short_opening_command_preserves_pre_roll_and_packet_tail() {
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    let io = duplex();
    let control = io.start().await;
    let mic = io.microphones.lock().unwrap()[0].clone();
    let mut samples = vec![0; 320];
    samples.extend([2048; 960]);
    samples.extend([0; 160]);
    for packet in samples.chunks(480) {
        mic.unbounded_send(packet.to_vec()).unwrap();
    }
    until(|| !io.brain_inputs.lock().unwrap().is_empty()).await;
    let inputs = io.brain_inputs.lock().unwrap().clone();
    assert!(matches!(&inputs[0], BrainInput::Audio(pcm) if *pcm == samples));
    control.stop().await.unwrap();
}

#[tokio::test]
#[ignore = "wall-clock benchmark with paced synthetic microphone packets"]
async fn scripted_speech_to_verified_click() {
    use deskdrive::{
        control::{ResultMsg, start_control},
        desktop::{FakeDesktop, MouseButton, NormPoint, Primitive},
        models::{ModelBundle, Target},
    };
    let _guard = SESSION.lock().await;
    for onset_ms in [300, 60] {
        performance::Preferences {
            onset_ms,
            ..Default::default()
        }
        .apply();
        performance::reset();
        let mut times = Vec::new();
        for _ in 0..20 {
            let io = duplex();
            let desktop = Arc::new(FakeDesktop::new());
            let control = start_control(
                support::config(),
                desktop.clone(),
                io.clone(),
                Some(io.clone()),
                ModelBundle {
                    speech: io.clone(),
                    brain: io.clone(),
                    motor: io.clone(),
                    verify: io.clone(),
                    capabilities: io.capabilities,
                },
            )
            .await
            .unwrap();
            let mic = io.microphones.lock().unwrap()[0].clone();
            let start = tokio::time::Instant::now();
            for packet in 1..=30 {
                tokio::time::sleep_until(start + Duration::from_millis(packet * 10)).await;
                mic.unbounded_send(vec![2048; 160]).unwrap();
                if !io.brains.lock().unwrap().is_empty() {
                    break;
                }
            }
            until(|| io.brain_inputs.lock().unwrap().len() >= 2).await;
            let brain = io.brains.lock().unwrap()[0].1.clone();
            let point = NormPoint { x: 0.75, y: 0.5 };
            brain
                .unbounded_send(BrainEvent::Update {
                    envelope: envelope(&control.status().await.unwrap()),
                    update: Update::Ready(Action::Click {
                        target: Target::Point(point),
                        button: MouseButton::Left,
                        count: 1,
                    }),
                })
                .unwrap();
            until(|| {
                io.brain_inputs.lock().unwrap().iter().any(|i| {
                    matches!(
                        i,
                        BrainInput::ToolResult {
                            result: ResultMsg::Verified(_),
                            ..
                        }
                    )
                })
            })
            .await;
            times.push(start.elapsed());
            assert!(matches!(
                desktop.recorded().as_slice(),
                [Primitive::Click { point: p, .. }] if *p == point
            ));
            assert!(desktop.held_buttons().is_empty());
            control.stop().await.unwrap();
        }
        times.sort_unstable();
        println!(
            "Synthetic PCM to verified click, onset {onset_ms} ms, n=20, p50 {:?}, p95 {:?}",
            times[9], times[18]
        );
        assert_eq!(performance::report().counters["Speech starts"], 20);
    }
}

async fn until(check: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !check() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

#[cfg(windows)]
#[tokio::test]
async fn applying_settings_reconnects_only_the_selected_voice_provider() {
    use deskdrive::models::ModelBundle;
    let _guard = SESSION.lock().await;
    let first = duplex();
    let second = duplex();
    let control = first.start().await;
    let bundle = ModelBundle {
        speech: second.clone(),
        brain: second.clone(),
        motor: second.clone(),
        verify: second.clone(),
        capabilities: second.capabilities,
    };
    control.open_settings().await.unwrap();
    assert!(first.speech_tokens.lock().unwrap()[0].is_cancelled());
    control
        .close_settings(Some(bundle.clone()), true)
        .await
        .unwrap();
    let mic = first.microphones.lock().unwrap()[1].clone();
    mic.unbounded_send(vec![2048; 4800]).unwrap();
    until(|| !second.brains.lock().unwrap().is_empty()).await;
    assert!(first.brains.lock().unwrap().is_empty());
    control.stop().await.unwrap();
    let text_only = Arc::new(Harness::default());
    let control = text_only.start().await;
    control.open_settings().await.unwrap();
    control.close_settings(Some(bundle), false).await.unwrap();
    assert_eq!(second.microphones.lock().unwrap().len(), 0);
    assert_eq!(second.speech_tokens.lock().unwrap().len(), 1);
    assert!(text_only.microphones.lock().unwrap().is_empty());
    control.stop().await.unwrap();
}

#[tokio::test]
async fn offline_pause_resume_redirect_and_takeover_do_not_replay_inputs() {
    use deskdrive::{control::SessionState, desktop::InputKind, models::SpeechEvent};
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    let io = Arc::new(Harness {
        capabilities: ModelCapabilities {
            speech_input: true,
            ..Default::default()
        },
        ..Default::default()
    });
    let control = io.start().await;
    let mic = io.microphones.lock().unwrap()[0].clone();
    let say = |text: &str| {
        io.scripted_speech
            .lock()
            .unwrap()
            .push_back(SpeechEvent::Final(text.into()));
        mic.unbounded_send(vec![0; 160]).unwrap();
    };
    say("Find the draft");
    until(|| io.brain_inputs.lock().unwrap().len() >= 2).await;
    let first = io.brains.lock().unwrap()[0].0.clone();
    say("Wait");
    until(|| first.cancellation_token.is_cancelled()).await;
    assert_eq!(
        control.status().await.unwrap().state,
        SessionState::Listening
    );
    assert_eq!(io.brains.lock().unwrap().len(), 1);
    say("Continue");
    until(|| io.brain_inputs.lock().unwrap().len() >= 4).await;
    let inputs = io.brain_inputs.lock().unwrap().clone();
    assert!(matches!(&inputs[2], BrainInput::Text(t) if t.contains("Find the draft")));
    let BrainInput::Observation { observation, .. } = &inputs[3] else {
        panic!("missing fresh observation");
    };
    assert!(observation.observation_id > 1);
    say("Actually, find the report");
    until(|| io.brain_inputs.lock().unwrap().len() >= 6).await;
    let redirected = io.brain_inputs.lock().unwrap()[4].clone();
    assert!(matches!(redirected, BrainInput::Text(t) if t == "Actually, find the report"));
    let last = io.brains.lock().unwrap()[2].0.clone();
    io.physical(InputKind::Motion { dx: 12., dy: 0. });
    until(|| last.cancellation_token.is_cancelled()).await;
    assert_eq!(control.status().await.unwrap().state, SessionState::Paused);
    assert!(io.applied.lock().unwrap().is_empty());
    control.stop().await.unwrap();
}

#[tokio::test]
async fn service_loss_replans_before_motion_and_pauses_after_press() {
    use deskdrive::{
        control::{ResultMsg, SessionState},
        desktop::{MouseButton, NormPoint, PointerState, Primitive},
        models::{MotorEvent, Target, TimedPointerState},
    };
    use std::sync::atomic::Ordering;
    let _guard = SESSION.lock().await;
    performance::Preferences {
        automation: false,
        ..Default::default()
    }
    .apply();
    for (continuous_motor, pressed) in [(false, false), (true, false), (true, true)] {
        let io = Arc::new(Harness {
            capabilities: ModelCapabilities {
                continuous_motor,
                ..Default::default()
            },
            ..Default::default()
        });
        io.motor_offline.store(true, Ordering::Relaxed);
        let control = io.start().await;
        let frame = control.observe(Default::default()).await.unwrap();
        if pressed {
            *io.motor_events.lock().unwrap() = Some(vec![MotorEvent::Samples {
                observation_id: frame.observation_id,
                timed_pointer_states: vec![TimedPointerState {
                    offset: Duration::ZERO,
                    state: PointerState {
                        point: NormPoint { x: 0.2, y: 0.3 },
                        left: true,
                        right: false,
                        scroll: 0,
                    },
                }],
            }]);
        }
        let result = control
            .submit(
                envelope(&control.status().await.unwrap()),
                Update::Ready(Action::Click {
                    target: Target::Query("Draft".into()),
                    button: MouseButton::Left,
                    count: 1,
                }),
            )
            .await;
        let status = control.status().await.unwrap();
        if pressed {
            assert!(result.is_err());
            assert_eq!(status.state, SessionState::Paused);
            assert!(io.trace.lock().unwrap().contains(&"release"));
            assert!(matches!(
                io.applied.lock().unwrap().as_slice(),
                [(_, Primitive::Move { .. }), (_, Primitive::Press { .. })]
            ));
        } else {
            assert!(matches!(result, Ok(ResultMsg::Failed(s)) if s.contains("fresh screen")));
            assert!(status.observation_id.unwrap() > frame.observation_id);
            assert!(io.applied.lock().unwrap().is_empty());
        }
        assert_eq!(io.goals.lock().unwrap().len(), 1);
        control.stop().await.unwrap();
    }
}

#[tokio::test]
async fn voice_releases_an_active_drag_and_stops_the_next_click() {
    use deskdrive::{
        desktop::{MouseButton, NormPoint, PointerState, Primitive},
        models::{MotorEvent, Target, TimedPointerState},
    };
    let _guard = SESSION.lock().await;
    performance::Preferences {
        automation: false,
        ..Default::default()
    }
    .apply();
    for drag in [false, true] {
        let mut io = duplex();
        Arc::get_mut(&mut io).unwrap().capabilities.continuous_motor = true;
        let control = io.start().await;
        let mic = io.microphones.lock().unwrap()[0].clone();
        mic.unbounded_send(vec![2048; 960]).unwrap();
        until(|| io.brain_inputs.lock().unwrap().len() >= 2).await;
        let status = control.status().await.unwrap();
        let (old, brain) = io.brains.lock().unwrap()[0].clone();
        let row = |ms, left| TimedPointerState {
            offset: Duration::from_millis(ms),
            state: PointerState {
                point: NormPoint { x: 0.4, y: 0.4 },
                left,
                right: false,
                scroll: 0,
            },
        };
        let (action, rows) = if drag {
            (
                Action::Drag {
                    from: Target::Query("handle".into()),
                    to: Target::Query("panel".into()),
                },
                vec![row(0, true), row(500, false)],
            )
        } else {
            (
                Action::Click {
                    target: Target::Query("Next".into()),
                    button: MouseButton::Left,
                    count: 2,
                },
                vec![
                    row(0, true),
                    row(10, false),
                    row(200, true),
                    row(210, false),
                ],
            )
        };
        *io.motor_events.lock().unwrap() = Some(vec![MotorEvent::Samples {
            observation_id: status.observation_id.unwrap(),
            timed_pointer_states: rows,
        }]);
        brain
            .unbounded_send(BrainEvent::Update {
                envelope: envelope(&status),
                update: Update::Ready(action),
            })
            .unwrap();
        let count = if drag { 2 } else { 4 };
        until(|| io.applied.lock().unwrap().len() == count).await;
        io.trace.lock().unwrap().clear();
        mic.unbounded_send(vec![0; 2400]).unwrap();
        mic.unbounded_send(vec![2048; 960]).unwrap();
        until(|| io.brains.lock().unwrap().len() == 2).await;
        assert!(old.cancellation_token.is_cancelled());
        assert!(io.trace.lock().unwrap().contains(&"release"));
        assert_eq!(io.applied.lock().unwrap().len(), count);
        assert_eq!(
            io.applied
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, input)| matches!(input, Primitive::Press { .. }))
                .count(),
            1
        );
        control.stop().await.unwrap();
    }
}

#[tokio::test]
async fn mid_sentence_pauses_preserve_every_sample_on_one_connection() {
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    let io = duplex();
    let control = io.start().await;
    let mic = io.microphones.lock().unwrap()[0].clone();
    let mut expected = Vec::new();
    for (level, packets) in [
        (120, 10),
        (450, 5),
        (0, 20),
        (2100, 9),
        (0, 10),
        (1600, 5),
        (1700, 1),
    ] {
        for _ in 0..packets {
            let packet = vec![level; 320];
            expected.extend_from_slice(&packet);
            mic.unbounded_send(packet).unwrap();
        }
    }
    until(|| {
        io.brain_inputs
            .lock()
            .unwrap()
            .iter()
            .any(|input| matches!(input, BrainInput::Audio(pcm) if pcm.last() == Some(&1700)))
    })
    .await;
    let received: Vec<_> = io
        .brain_inputs
        .lock()
        .unwrap()
        .iter()
        .filter_map(|input| {
            if let BrainInput::Audio(pcm) = input {
                Some(pcm)
            } else {
                None
            }
        })
        .flatten()
        .copied()
        .collect();
    assert_eq!(io.brains.lock().unwrap().len(), 1);
    assert_eq!(received.len(), expected.len());
    assert_eq!(received, expected);
    control.stop().await.unwrap();
}

#[tokio::test]
async fn immediate_reply_ignores_speaker_echo_but_allows_barge_in_without_silence() {
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    let io = duplex();
    let control = io.start().await;
    let mic = io.microphones.lock().unwrap()[0].clone();
    mic.unbounded_send(vec![2048; 960]).unwrap();
    until(|| io.brain_inputs.lock().unwrap().len() >= 2).await;
    let (old, brain) = io.brains.lock().unwrap()[0].clone();
    brain
        .unbounded_send(BrainEvent::Audio(vec![1000; 24000]))
        .unwrap();
    until(|| io.trace.lock().unwrap().contains(&"play")).await;
    io.trace.lock().unwrap().clear();
    mic.unbounded_send(vec![900; 960]).unwrap();
    until(|| io.brain_inputs.lock().unwrap().len() >= 3).await;
    assert!(!old.cancellation_token.is_cancelled());
    mic.unbounded_send(vec![2400; 3200]).unwrap();
    until(|| io.brains.lock().unwrap().len() == 2).await;
    until(|| {
        io.brain_inputs.lock().unwrap().iter().any(|i| {
            matches!(i, BrainInput::Audio(p) if p.len() == 3200 && p.iter().all(|v| *v == 2400))
        })
    })
    .await;
    assert!(old.cancellation_token.is_cancelled());
    assert!(io.trace.lock().unwrap().contains(&"flush"));
    assert!(io.applied.lock().unwrap().is_empty());
    control.stop().await.unwrap();
}

#[tokio::test]
async fn local_speech_preempts_a_blocked_sequence_without_provider_ack() {
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    let io = Arc::new(Harness {
        capabilities: ModelCapabilities {
            speech_input: true,
            brain_audio_input: true,
            ..Default::default()
        },
        ..Default::default()
    });
    let control = io.start().await;
    let mic = io.microphones.lock().unwrap()[0].clone();
    mic.unbounded_send(vec![2048; 4800]).unwrap();
    until(|| io.brain_inputs.lock().unwrap().len() >= 2).await;
    let (old, brain) = io.brains.lock().unwrap()[0].clone();
    let status = control.status().await.unwrap();
    let first = envelope(&status);
    let mut second = first.clone();
    second.command_id = "later".into();
    second.seq += 1;
    brain
        .unbounded_send(BrainEvent::Sequence(vec![
            (first, Update::Ready(Action::Text("slow".into()))),
            (second, Update::Ready(Action::Text("must not run".into()))),
        ]))
        .unwrap();
    until(|| io.trace.lock().unwrap().contains(&"holding")).await;
    io.trace.lock().unwrap().clear();
    mic.unbounded_send(vec![0; 3200]).unwrap();
    mic.unbounded_send(vec![2048; 960]).unwrap();
    until(|| io.brains.lock().unwrap().len() == 2).await;
    until(|| {
        io.brain_inputs
            .lock()
            .unwrap()
            .iter()
            .any(|b| matches!(b,BrainInput::Audio(p) if p.len() == 4160 && p.starts_with(&[0; 3200]) && p.ends_with(&[2048; 960])))
    })
    .await;
    assert!(old.cancellation_token.is_cancelled());
    assert!(io.applied.lock().unwrap().is_empty());
    assert!(io.trace.lock().unwrap().contains(&"flush"));
    assert!(io.trace.lock().unwrap().contains(&"release"));
    assert_eq!(io.microphones.lock().unwrap().len(), 1);
    control.stop().await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn profiles_change_travel_time_and_reuse_only_identical_frames() {
    use deskdrive::desktop::*;
    use tokio_util::sync::CancellationToken;
    let _guard = SESSION.lock().await;
    let desktop = FakeDesktop::new();
    let mut prefs = performance::Preferences::default();
    let mut times = Vec::new();
    for mode in ["Precision", "Fast"] {
        prefs.speed(mode);
        prefs.apply();
        let frame = desktop.observe(CaptureRequest::default()).await.unwrap();
        let next = desktop.observe(CaptureRequest::default()).await.unwrap();
        assert_ne!(frame.observation_id, next.observation_id);
        assert_eq!(Arc::ptr_eq(&frame.frame, &next.frame), prefs.reuse);
        let mut samples = Vec::new();
        for n in 0..20 {
            let x = if n % 2 == 0 { 0.9 } else { 0.1 };
            let action = Primitive::Click {
                point: NormPoint { x, y: 0.5 },
                button: MouseButton::Left,
                count: 1,
            };
            let receipt = desktop
                .apply(next.observation_id, action, CancellationToken::new())
                .await
                .unwrap();
            samples.push(receipt.completed_at - receipt.started_at);
        }
        samples.sort_unstable();
        println!(
            "{mode} simulated click p50 {:?} p95 {:?}",
            samples[9], samples[18]
        );
        times.push((samples[9], samples[18]));
        assert!(desktop.held_buttons().is_empty());
    }
    assert!(times[0].0 >= Duration::from_millis(100));
    assert!(times[1].1 < times[0].0);
    let prior = desktop.observe(CaptureRequest::default()).await.unwrap();
    desktop.set_active_window(Some(WindowInfo {
        id: "new".into(),
        title: "Other app".into(),
        app: None,
        bounds: Some(Rect {
            x: 100,
            y: 100,
            width: 320,
            height: 240,
        }),
    }));
    prefs.region = 2;
    prefs.apply();
    let cropped = desktop.observe(CaptureRequest::default()).await.unwrap();
    assert_eq!(cropped.frame.dimensions(), (320, 240));
    let result = desktop
        .apply(
            prior.observation_id,
            Primitive::Text("stale".into()),
            CancellationToken::new(),
        )
        .await;
    assert!(matches!(result, Err(DesktopError::StaleObservation(_))));
}

#[tokio::test]
async fn dashboard_reads_bounded_counters_without_resetting_them() {
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    performance::reset();
    for n in 0..256 {
        deskdrive::debug::time("Capture", Duration::from_millis(n));
    }
    let start = std::time::Instant::now();
    for _ in 0..1000 {
        let report = performance::report();
        let row = report.rows.iter().find(|r| r.0 == "Capture").unwrap();
        assert_eq!(row.1.map(|v| v.as_millis()), [255, 191, 249]);
    }
    println!("Mean single-stage report time {:?}", start.elapsed() / 1000);
    performance::reset();
    assert!(performance::report().rows.is_empty());
}

#[tokio::test]
async fn uncertain_paragraph_is_dispatched_only_once() {
    use deskdrive::desktop::Primitive;
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    let io = Arc::new(Harness::default());
    let control = io.start().await;
    let text = "\nI will be late tonight, but don't wait up for me.";
    control
        .command(format!("Add a new paragraph{text}"))
        .await
        .unwrap();
    until(|| !io.brains.lock().unwrap().is_empty()).await;
    let (_, brain) = io.brains.lock().unwrap()[0].clone();
    for i in 1..=2 {
        let mut e = envelope(&control.status().await.unwrap());
        e.command_id = format!("entry-{i}");
        brain
            .unbounded_send(BrainEvent::Update {
                envelope: e,
                update: Update::Ready(Action::Text(text.into())),
            })
            .unwrap();
        until(|| {
            io.brain_inputs
                .lock()
                .unwrap()
                .iter()
                .filter(|v| matches!(v, BrainInput::ToolResult { .. }))
                .count()
                == i
        })
        .await;
    }
    let applied = io.applied.lock().unwrap();
    assert_eq!(applied.len(), 1);
    assert_eq!(applied[0].1, Primitive::Text(text.into()));
}

#[tokio::test]
async fn same_window_sequence_waits_for_success_and_rejects_a_focus_change() {
    use std::sync::atomic::Ordering;
    let _guard = SESSION.lock().await;
    performance::Preferences::default().apply();
    for expected_steps in [0, 1, 2] {
        let io = Arc::new(Harness::default());
        let control = io.start().await;
        control.command("enter text".into()).await.unwrap();
        until(|| !io.brains.lock().unwrap().is_empty()).await;
        let (_, brain) = io.brains.lock().unwrap()[0].clone();
        let status = control.status().await.unwrap();
        let first = envelope(&status);
        let mut next = first.clone();
        next.seq += 1;
        next.command_id = "second".into();
        if expected_steps == 0 {
            io.window.store(8, Ordering::Relaxed);
        } else if expected_steps == 1 {
            *io.focus_after_input.lock().unwrap() = Some(8);
        }
        brain
            .unbounded_send(BrainEvent::Sequence(vec![
                (first, Update::Ready(Action::Text("first".into()))),
                (next, Update::Ready(Action::Text("second".into()))),
            ]))
            .unwrap();
        until(|| {
            io.brain_inputs
                .lock()
                .unwrap()
                .iter()
                .filter(|i| matches!(i, BrainInput::ToolResult { .. }))
                .count()
                == 2
        })
        .await;
        assert_eq!(io.applied.lock().unwrap().len(), expected_steps);
        if expected_steps == 1 {
            use deskdrive::control::ResultMsg;
            until(|| {
                io.brain_inputs.lock().unwrap().iter().any(|i| {
                    matches!(i, BrainInput::Observation { observation, .. }
                        if observation.active_window.as_ref().is_some_and(|w| w.id == "8"))
                })
            })
            .await;
            assert!(io.brain_inputs.lock().unwrap().iter().any(|i| {
                matches!(i, BrainInput::ToolResult {
                    command_id, result: ResultMsg::Failed(_)
                } if command_id == "second")
            }));
            let mut fresh = envelope(&control.status().await.unwrap());
            fresh.command_id = "replanned".into();
            brain
                .unbounded_send(BrainEvent::Update {
                    envelope: fresh,
                    update: Update::Ready(Action::Text("new window".into())),
                })
                .unwrap();
            until(|| io.applied.lock().unwrap().len() == 2).await;
            assert!(matches!(
                &io.applied.lock().unwrap()[1].1,
                deskdrive::desktop::Primitive::Text(t) if t == "new window"
            ));
        }
        control.stop().await.unwrap();
    }
}
