use super::*;
use crate::overlay::render::Renderer;
use std::sync::mpsc::{self, RecvTimeoutError};

// The session owns the sender. All HWNDs are created and dropped on the pump thread.
pub struct FocusOverlay(mpsc::SyncSender<()>);

impl FocusOverlay {
    pub fn start(desktop: Arc<Win32Desktop>, width: u32, color: [u8; 3]) -> io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new().name("DeskDrive focus".into()).spawn(move || {
            let Ok(_pixels) = PhysicalPixels::enter() else { return };
            if register_layers().is_err() {
                return;
            }
            let mut outline = Outline::default();
            let mut badges = Vec::new();
            let mut until = Instant::now();
            let mut renderer = None;
            loop {
                match rx.recv_timeout(Duration::from_millis(33)) {
                    Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                    Ok(()) => {
                        badges = identify(&desktop, renderer.get_or_insert_with(Renderer::new));
                        until = Instant::now() + Duration::from_secs(2);
                    }
                }
                unsafe {
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                if Instant::now() >= until {
                    badges.clear();
                }
                if width == 0 || desktop.focus_bounds()
                    .and_then(|bounds| outline.draw_border(bounds, width, color)).is_none()
                {
                    outline = Outline::default();
                }
            }
        })?;
        Ok(Self(tx))
    }

    pub fn show_numbers(&self) -> bool {
        !matches!(self.0.try_send(()), Err(mpsc::TrySendError::Disconnected(_)))
    }
}

fn identify(desktop: &Win32Desktop, renderer: &mut Renderer) -> Vec<Layer> {
    let Ok(screens) = desktop.screens() else { return Vec::new() };
    screens.into_iter().enumerate().filter_map(|(index, screen)| {
        let b = screen.bounds;
        let size = ((144.0 * screen.scale_factor) as u32).min(b.width).min(b.height);
        let pixels = renderer.screen_number(index + 1, size)?;
        let layer = Layer::new(WS_EX_TRANSPARENT).ok()?;
        if !exclude_from_capture(layer.0) {
            return None;
        }
        layer.draw(&pixels, Rect {
            x: b.x + ((b.width - size) / 2) as i32,
            y: b.y + ((b.height - size) / 2) as i32,
            width: size,
            height: size,
        }).ok()?;
        unsafe { ShowWindow(layer.0, SW_SHOWNOACTIVATE) };
        Some(layer)
    }).collect()
}
