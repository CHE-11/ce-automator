//! Exercise the configured vision adapter without a desktop driver or a screen capture.
use super::{Description, Failure, Settings, grounding};
use crate::desktop::{CaptureSource, Observation, Rect};
use image::{Rgba, RgbaImage};
use serde::Serialize;
use std::{sync::Arc, time::Instant};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IconResult {
    pub icon: &'static str,
    pub outcome: &'static str,
    pub elapsed_ms: u64,
}

const ICONS: [&str; 4] = ["Search", "Close", "Add", "Minimize"];

// Each tile is 48 px wide. Change the order and height between requests so
// the same prediction cannot solve every case. Coordinates are fixture-local.
fn toolbar(index: usize) -> (Observation, Option<Rect>) {
    let mut frame = RgbaImage::from_pixel(640, 240, Rgba([236, 239, 244, 255]));
    let bounds = Rect {
        x: -720,
        y: 176,
        width: 640,
        height: 240,
    };
    let mut target = None;
    let top = [20, 154, 48, 120, 96][index];
    for slot in 0..4 {
        let icon = (slot + [2, 1, 3, 2, 1][index]) % 4;
        let left = 68 + slot as i32 * 152;
        if icon == index {
            target = Some(Rect {
                x: bounds.x + left,
                y: bounds.y + top,
                width: 48,
                height: 48,
            });
        }
        for y in -24i32..24 {
            for x in -24i32..24 {
                let ink = match icon {
                    0 => {
                        (64..=121).contains(&((x + 3).pow(2) + (y + 3).pow(2)))
                            || ((4..=14).contains(&x) && (y - x).abs() <= 2)
                    }
                    1 => (x.abs() - y.abs()).abs() <= 2 && x.abs().max(y.abs()) <= 11,
                    2 => x.abs().min(y.abs()) <= 1 && x.abs().max(y.abs()) <= 12,
                    _ => y.abs() <= 1 && x.abs() <= 12,
                };
                let color = if ink {
                    [255, 255, 255, 255]
                } else {
                    [38, 48, 67, 255]
                };
                frame.put_pixel((left + x + 24) as u32, (top + y + 24) as u32, Rgba(color));
            }
        }
    }
    (
        Observation {
            observation_id: index as u64 + 1,
            captured_at: tokio::time::Instant::now(),
            source: CaptureSource::Window,
            frame: Arc::new(frame),
            bounds,
            monitors: vec![],
            pointer: None,
            active_window: None,
        },
        target,
    )
}

impl Settings {
    pub async fn benchmark_icons(&self) -> Result<Vec<IconResult>, String> {
        self.validate()?;
        if self.endpoint.trim().is_empty() || self.model.trim().is_empty() {
            return Err("Enter a grounding endpoint and model first.".into());
        }
        let mut results = Vec::new();
        for (index, icon) in ICONS.into_iter().chain(["Trash"]).enumerate() {
            let (obs, target) = toolbar(index);
            let query = Description {
                role: "button".into(),
                description: format!("the {icon} icon"),
                ..Default::default()
            };
            let start = Instant::now();
            let proposal = grounding::locate(self, &obs, &query, obs.bounds).await;
            let outcome = match (proposal, target) {
                (Ok(c), Some(r)) if r.contains(c.physical.0, c.physical.1) => "hit",
                (Ok(_), Some(_)) => "miss",
                (Ok(_), None) => "falsePositive",
                (Err(Failure::Unresolved), None) => "absent",
                (Err(Failure::Unresolved), Some(_)) => "unresolved",
                (Err(Failure::Blocked), _) => "invalid",
                (Err(_), _) => "error",
            };
            results.push(IconResult {
                icon,
                outcome,
                elapsed_ms: start.elapsed().as_millis() as u64,
            });
        }
        Ok(results)
    }
}
