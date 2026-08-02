pub mod server;
pub mod ui;

use std::sync::mpsc;

use anyhow::{Result, bail};
use gpui::{App, AppContext as _};
use gpui_platform::application;
use promptus_core::{Limits, ServerMessage, SurfaceDocument, validate_surface};

/// Render one request in this process. The GPUI event loop exits when its last
/// request window closes, so no background daemon survives the calling client.
pub fn run_embedded(surface: SurfaceDocument) -> Result<Vec<ServerMessage>> {
    if let Err(errors) = validate_surface(&surface, &Limits::default()) {
        bail!(
            "surface failed validation: {}",
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        );
    }

    let (response_tx, response_rx) = mpsc::channel();
    application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let coordinator = cx.new(|_| ui::Coordinator::empty());
        coordinator.update(cx, |coordinator, cx| {
            coordinator.present_embedded(surface, response_tx, cx);
        });
        if cx.windows().is_empty() {
            cx.quit();
        } else {
            cx.activate(true);
        }
    });

    let messages: Vec<_> = response_rx.try_iter().collect();
    if messages.is_empty() {
        bail!("embedded renderer exited without producing a result");
    }
    Ok(messages)
}
