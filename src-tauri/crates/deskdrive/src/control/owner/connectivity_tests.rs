use super::*;
use crate::{audio::MockAudio, desktop::FakeDesktop, models::routing, overlay::FakeOverlay};

#[tokio::test]
async fn offline_start_and_connection_loss_require_manual_resume() {
    let mut routes = routing::RoutingConfig::default();
    routes.routing.speech = "passthrough".into();
    let mut owner = Owner::new(
        ControlConfig::default(),
        Arc::new(FakeDesktop::new()),
        Arc::new(FakeOverlay::new()),
        Some(Arc::new(MockAudio::new())),
        routing::build_models(&routes).unwrap(),
    );
    owner.start_with_connectivity(true);
    for _ in 0..2 {
        assert_eq!(owner.scene().pill, PillState::Offline);
        assert!(owner.resume().await.is_err());
        assert!(owner.speech.is_none());
        owner.connectivity_changed(false).await;
        assert_eq!(owner.scene().pill, PillState::Paused);
        assert!(owner.speech.is_none());
        owner.resume().await.unwrap();
        assert_eq!(owner.scene().pill, PillState::Listening);
        assert!(owner.speech.is_some());
        owner.connectivity_changed(true).await;
    }
}
