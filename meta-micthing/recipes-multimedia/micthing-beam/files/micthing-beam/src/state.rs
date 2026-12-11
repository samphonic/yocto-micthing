//! State shared between the audio thread (std), the web server and input readers (tokio).

use std::{
    path::PathBuf,
    sync::{
        Mutex, RwLock,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
};

use serde::Serialize;
use tokio::sync::{broadcast, watch};

use crate::settings::Settings;

/// Angles the scan display covers, degrees, + = up.
pub const SCAN_ANGLES: [f64; 13] = [
    -90.0, -75.0, -60.0, -45.0, -30.0, -15.0, 0.0, 15.0, 30.0, 45.0, 60.0, 75.0, 90.0,
];

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Levels {
    /// per-mic peak dBFS, physical order bottom -> top
    pub mics_db: [f64; 4],
    pub out_peak_db: f64,
    pub out_rms_db: f64,
    /// beam RMS dBFS per SCAN_ANGLES entry; empty when nobody is watching
    pub scan_db: Vec<f64>,
    pub xrun_in: u64,
    pub xrun_out: u64,
    pub dropped: u64,
    pub clipped: u64,
}

/// Pushed to UI clients as SSE `event` messages.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum UiEvent {
    /// device button: preset1..preset4, mute, back, select
    Key { key: &'static str, pressed: bool },
    /// knob detents (sign = direction)
    Knob { delta: i32 },
    Settings { settings: Settings },
    MicGain { db: f64 },
    /// audio pipeline problem (None = running fine)
    Audio { error: Option<String> },
    /// ask pages to reload (after pushing new UI files)
    Reload,
}

pub struct Shared {
    settings: RwLock<Settings>,
    generation: AtomicU64,
    dirty: AtomicBool,
    pub settings_path: Option<PathBuf>,
    pub levels: watch::Sender<Levels>,
    pub events: broadcast::Sender<UiEvent>,
    /// connected SSE clients; the scan only runs while someone is watching
    pub clients: AtomicUsize,
    pub mic_gain_db: Mutex<Option<f64>>,
    audio_error: Mutex<Option<String>>,
}

impl Shared {
    pub fn new(settings: Settings, settings_path: Option<PathBuf>) -> Self {
        Self {
            settings: RwLock::new(settings),
            generation: AtomicU64::new(1),
            dirty: AtomicBool::new(false),
            settings_path,
            levels: watch::Sender::new(Levels::default()),
            events: broadcast::Sender::new(64),
            clients: AtomicUsize::new(0),
            mic_gain_db: Mutex::new(None),
            audio_error: Mutex::new(None),
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings.read().unwrap().clone()
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Apply a change, wake the audio thread, tell UI clients, and mark for saving.
    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) -> Settings {
        let new = {
            let mut guard = self.settings.write().unwrap();
            let mut next = guard.clone();
            f(&mut next);
            *guard = next.sanitized();
            guard.clone()
        };
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.dirty.store(true, Ordering::Release);
        let _ = self.events.send(UiEvent::Settings { settings: new.clone() });
        new
    }

    /// Persist if changed since the last call. Called periodically, so slider drags
    /// don't turn into a write per step.
    pub fn save_if_dirty(&self) {
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return;
        }
        if let Some(path) = &self.settings_path
            && let Err(e) = self.settings().save(path)
        {
            eprintln!("micthing-beam: save {}: {e}", path.display());
        }
    }

    pub fn audio_error(&self) -> Option<String> {
        self.audio_error.lock().unwrap().clone()
    }

    pub fn set_audio_error(&self, error: Option<String>) {
        let mut cur = self.audio_error.lock().unwrap();
        if *cur != error {
            cur.clone_from(&error);
            let _ = self.events.send(UiEvent::Audio { error });
        }
    }

    pub fn scan_wanted(&self) -> bool {
        self.clients.load(Ordering::Acquire) > 0
    }
}
