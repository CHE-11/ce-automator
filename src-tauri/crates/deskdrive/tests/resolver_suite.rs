use deskdrive::{
    desktop::{NormPoint, Rect},
    models::Target,
    resolver::{
        ocr::{Word, phrases},
        ranking::choose,
        validation::*,
        *,
    },
};

fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}
fn word(text: &str, x: i32, line: u32) -> Word {
    Word {
        text: text.into(),
        line,
        bounds: rect(x, 300, 40, 18),
    }
}

#[test]
fn retry_in_left_pane_uses_physical_origin_and_exact_phrase() {
    let area = rect(506, 176, 1257, 760);
    let words = [
        word("Try", 550, 0),
        word("again!", 595, 0),
        word("Try", 1330, 1),
        word("again", 1375, 1),
    ];
    let request = describe(
        &Target::Query("Try again".into()),
        "Please click the Try again button on the left side pane.",
    )
    .unwrap();
    assert_eq!(request.region, "left pane");
    assert_eq!(request.role, "button");
    assert_eq!(
        choose(phrases(&words, &request.label, area)),
        Err(Failure::Ambiguous)
    );
    let selected = choose(phrases(
        &words,
        &request.label,
        region(area, &request.region).unwrap(),
    ))
    .unwrap();
    assert_eq!(selected.physical, (592, 309));
    assert!(
        phrases(
            &[word("Try", 550, 0), word("again", 595, 1)],
            "Try again",
            area
        )
        .is_empty()
    );
    assert!(
        phrases(
            &[word("Try", 550, 0), word("again", 955, 0)],
            "Try again",
            area
        )
        .is_empty()
    );
}

#[test]
fn wrong_points_never_authorize_input() {
    let screen = rect(1044, 0, 1516, 1039);
    let p = NormPoint { x: 0.255, y: 0.018 };
    assert_eq!(1783 - p.to_pixel(screen).unwrap().0, 353);
    for point in [
        p,
        NormPoint { x: 0.5, y: 0.5 },
        NormPoint { x: 0.118, y: 0.071 },
    ] {
        for _ in 0..3 {
            assert_eq!(
                describe(&Target::Point(point), "click Steps Recorder"),
                Err(Failure::Unresolved)
            );
        }
    }
    assert!(describe(&Target::Query(r#"{"bounds":{"x":1}}"#.into()), "").is_err());
    assert_eq!(
        user_click("click at 1783, 19", screen)
            .unwrap()
            .to_pixel(screen)
            .unwrap(),
        (1783, 19)
    );
    assert!(user_click("click at 0, 19", screen).is_none());
    assert!(user_click("maybe click at 1783, 19", screen).is_none());
}
#[test]
fn role_and_geometry_are_independent_of_model_hints() {
    for (query, label, role) in [
        ("Styles tab", "Styles", "tab"),
        ("Steps Recorder tab", "Steps Recorder", "tab"),
        ("New tab", "New tab", "button"),
    ] {
        let d = describe(&Target::Query(query.into()), "").unwrap();
        assert_eq!((d.label.as_str(), d.role.as_str()), (label, role));
    }
    for area in [
        rect(0, 0, 2560, 1080),
        rect(-1920, -360, 1920, 1080),
        rect(506, 176, 1257, 760),
        rect(1044, 0, 1516, 1039),
    ] {
        for scale in [1., 1.25, 1.5, 2.] {
            let (x, y) = center(area);
            let p = NormPoint::from_pixel(area, x, y).unwrap();
            let small = rect(
                0,
                0,
                (area.width as f64 / scale) as u32,
                (area.height as f64 / scale) as u32,
            );
            let (a, b) = p.to_pixel(small).unwrap();
            let (u, v) = NormPoint::from_pixel(small, a, b)
                .unwrap()
                .to_pixel(area)
                .unwrap();
            assert!(x.abs_diff(u) <= 1 && y.abs_diff(v) <= 1)
        }
    }
    assert!(relative(
        rect(120, 4, 30, 30),
        "beside",
        rect(5, 5, 110, 28)
    ));
    assert!(!relative(
        rect(420, 4, 30, 30),
        "beside",
        rect(5, 5, 110, 28)
    ));
    assert!(!contains(rect(0, 0, 30, 30), rect(25, 0, 10, 10)));
}
#[test]
fn local_defaults_and_cloud_consent() {
    let mut profile: Settings = serde_json::from_str("{}").unwrap();
    assert!(profile.ocr && profile.endpoint.is_empty());
    profile.endpoint = "http://127.0.0.1:8080/v1".into();
    assert!(profile.validate().is_ok());
    profile.endpoint = "https://example.invalid/v1".into();
    assert!(profile.validate().is_err());
    profile.allow_remote = true;
    assert!(profile.validate().is_ok());
    profile.endpoint = "http://example.invalid/v1".into();
    assert!(profile.validate().is_err());
}
#[test]
fn conflicts_require_clarification() {
    let area = rect(0, 0, 2560, 1080);
    let mut candidates = phrases(
        &[word("Styles", 140, 0), word("Styles", 340, 0)],
        "Styles",
        area,
    );
    candidates[1].method = "grounding";
    candidates[1].quality = 1;
    assert_eq!(choose(candidates), Err(Failure::Ambiguous));
}

fn frame() -> deskdrive::desktop::Observation {
    let area = rect(506, 176, 1257, 760);
    deskdrive::desktop::Observation {
        observation_id: 1,
        captured_at: tokio::time::Instant::now(),
        bounds: area,
        frame: std::sync::Arc::new(image::RgbaImage::new(64, 64)),
        active_window: Some(deskdrive::desktop::WindowInfo {
            id: "fixture".into(),
            title: "Editor".into(),
            app: Some("editor".into()),
            bounds: Some(area),
        }),
        source: deskdrive::desktop::CaptureSource::Window,
        monitors: vec![],
        pointer: None,
    }
}
#[test]
fn only_relocate_the_same_application_and_capture() {
    let before = frame();
    let mut after = frame();
    after
        .active_window
        .as_mut()
        .unwrap()
        .bounds
        .as_mut()
        .unwrap()
        .x += 50;
    after.active_window.as_mut().unwrap().title = "Changed title".into();
    assert!(may_relocate(&before, &after));
    after.source = deskdrive::desktop::CaptureSource::Monitor;
    assert!(!may_relocate(&before, &after));
    after.source = before.source;
    after.active_window.as_mut().unwrap().id = "another".into();
    assert!(!may_relocate(&before, &after));
}
#[tokio::test]
async fn cancelled_request_never_starts_discovery() {
    use deskdrive::models::Ctx;
    let ctx = Ctx {
        session_id: "fixture".into(),
        generation_id: 42,
        cancellation_token: Default::default(),
        deadline: tokio::time::Instant::now() + std::time::Duration::from_secs(1),
    };
    ctx.cancellation_token.cancel();
    let o = frame();
    let req = TargetRequest {
        original: "Click Styles",
        action: "click",
        target: Description {
            label: "Styles".into(),
            ..Default::default()
        },
        observation: &o,
    };
    let result = resolve(&ctx, req, |_| {
        panic!("discovery started after cancellation")
    })
    .await;
    assert_eq!(result.unwrap_err(), Failure::Stale);
}

#[test]
fn description_field_replay_uses_the_lower_half_and_preserves_ambiguity() {
    let raw:Description = serde_json::from_str(r#"{"description":"description input field towards the bottom of the page","role":"text field"}"#).unwrap();
    let target = Target::Semantic(Box::new(raw));
    let d = describe(&target, "").unwrap();
    assert_eq!(
        (&*d.label, &*d.region, &*d.role),
        ("description", "bottom", "text field")
    );
    let words = |x, y| Word {
        text: "Description:".into(),
        line: y as u32,
        bounds: rect(x, y, 110, 22),
    };
    for area in [
        rect(0, 0, 2560, 1080),
        rect(605, 176, 1249, 759),
        rect(-1536, 0, 1536, 864),
    ] {
        let roi = region(area, &d.region).unwrap();
        let mut candidates = vec![
            words(area.x + 50, area.y + 60),
            words(area.x + 50, roi.y + 40),
        ];
        let hit = choose(phrases(&candidates, &d.label, roi)).unwrap();
        assert_eq!(hit.physical, (area.x + 105, roi.y + 51));
        candidates.push(words(area.x + 250, roi.y + 90));
        assert!(matches!(
            choose(phrases(&candidates, &d.label, roi)),
            Err(Failure::Ambiguous)
        ));
        assert!(phrases(&candidates[..1], &d.label, roi).is_empty());
    }
}

#[test]
fn field_description_does_not_replace_explicit_or_ambiguous_targets() {
    let field = |description: &str| Description {
        description: description.into(),
        role: "text field".into(),
        ..Default::default()
    };
    for vague in [
        "empty input field",
        "title or description input field",
        "field below Description",
        "input field",
        "the text box",
    ] {
        assert!(field(vague).normalized("").label.is_empty(), "{vague}");
    }
    let mut d = field("Project name text field near the bottom");
    assert_eq!(d.clone().normalized("").label, "Project name");
    d.region = "top".into();
    assert!(d.clone().normalized("").label.is_empty());
    d.label = "Notes".into();
    assert_eq!(d.normalized("").label, "Notes");
}
