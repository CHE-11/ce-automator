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
            let mut outlines = Vec::<Outline>::new();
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
                let hover = desktop.hovered_source();
                if width == 0 && hover.is_none() {
                    outlines.clear();
                    continue;
                }
                let thickness = if width == 0 { 3 } else { width };
                let mut count = 0;
                let mut draw = |bounds| {
                    if count == outlines.len() {
                        outlines.push(Outline::default());
                    }
                    if outlines[count].draw_border(bounds, thickness, color).is_none() {
                        outlines[count] = Outline::default();
                    }
                    count += 1;
                };
                if hover == Some(DisplayChoice::All) {
                    if let Ok(screens) = desktop.screens() {
                        for screen in screens {
                            draw(screen.bounds);
                        }
                    }
                } else if let Some(bounds) = desktop.focus_bounds(hover.unwrap_or_else(|| desktop.choice())) {
                    draw(bounds);
                }
                outlines.truncate(count);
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
