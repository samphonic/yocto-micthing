//! Front-panel buttons and the knob, read straight from evdev so they work no
//! matter which window has focus. Buttons (gpio-keys-polled) and the knob
//! (rotary-encoder, REL_HWHEEL) are separate input devices; we find each by
//! its capabilities rather than by name.
//!
//! Mute is handled here, in the daemon, so it works even if the UI is broken.
//! Everything else is forwarded to the UI as `UiEvent`s.

use std::{path::PathBuf, sync::Arc, time::Duration};

use evdev::{Device, EventSummary, KeyCode, RelativeAxisCode};

use crate::state::{Shared, UiEvent};

const RETRY: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Buttons,
    Knob,
}

pub async fn listen(shared: Arc<Shared>) {
    tokio::join!(watch_kind(shared.clone(), Kind::Buttons), watch_kind(shared, Kind::Knob));
}

async fn watch_kind(shared: Arc<Shared>, kind: Kind) {
    loop {
        // not found (e.g. --in fake on a dev machine): keep looking quietly
        if let Some(path) = find(kind).await {
            eprintln!("micthing-beam: {kind:?} on {}", path.display());
            if let Err(e) = run(&path, &shared).await {
                eprintln!("micthing-beam: {kind:?} on {} ended: {e}", path.display());
            }
        }
        tokio::time::sleep(RETRY).await;
    }
}

async fn find(kind: Kind) -> Option<PathBuf> {
    tokio::task::spawn_blocking(move || {
        let mut paths: Vec<PathBuf> = std::fs::read_dir("/dev/input")
            .ok()?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("event")))
            .collect();
        paths.sort();
        paths.into_iter().find(|p| {
            let Ok(dev) = Device::open(p) else { return false };
            match kind {
                Kind::Buttons => dev.supported_keys().is_some_and(|k| k.contains(KeyCode::KEY_1)),
                Kind::Knob => dev
                    .supported_relative_axes()
                    .is_some_and(|a| a.contains(RelativeAxisCode::REL_HWHEEL)),
            }
        })
    })
    .await
    .ok()
    .flatten()
}

fn key_name(code: KeyCode) -> Option<&'static str> {
    Some(match code {
        KeyCode::KEY_1 => "preset1",
        KeyCode::KEY_2 => "preset2",
        KeyCode::KEY_3 => "preset3",
        KeyCode::KEY_4 => "preset4",
        KeyCode::KEY_M => "mute",
        KeyCode::KEY_ESC => "back",
        KeyCode::KEY_ENTER => "select",
        _ => return None,
    })
}

async fn run(path: &PathBuf, shared: &Shared) -> std::io::Result<()> {
    let device = Device::open(path)?;
    let mut events = device.into_event_stream()?;
    loop {
        let event = events.next_event().await?;
        match event.destructure() {
            // value: 1 = press, 0 = release, 2 = autorepeat (ignored)
            EventSummary::Key(_, code, value @ (0 | 1)) => {
                let Some(key) = key_name(code) else { continue };
                let pressed = value == 1;
                if key == "mute" && pressed {
                    shared.update_settings(|s| s.muted = !s.muted);
                }
                let _ = shared.events.send(UiEvent::Key { key, pressed });
            }
            EventSummary::RelativeAxis(_, RelativeAxisCode::REL_HWHEEL, delta) => {
                let _ = shared.events.send(UiEvent::Knob { delta });
            }
            _ => {}
        }
    }
}
