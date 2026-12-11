//! HTTP API + static UI.
//!
//!   GET  /api/state      settings, mic gain, latest levels
//!   GET  /api/events     SSE: `levels` (~15/s) and `event` (UiEvent) messages
//!   POST /api/settings   partial settings JSON, merged into the current ones
//!   POST /api/mic-gain   {"db": 25}            (via micthing-mic-gain)
//!   POST /api/time       {"epochMs": ...}       set the clock (no RTC, no NTP here)
//!   POST /api/reload     tell every page to reload (after pushing UI files)
//!   GET  /*              UI files: dev dir first (if present), then the image's copy

use std::{convert::Infallible, net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderValue, StatusCode, header},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_stream::{
    Stream, StreamExt,
    wrappers::{BroadcastStream, WatchStream},
};
use tower_http::{services::ServeDir, set_header::SetResponseHeaderLayer};

use crate::{settings::Settings, state::Shared};

/// chromium-kiosk's drop-in waits for this before loading the page.
pub const READY_FLAG: &str = "/run/micthing-ui.ready";

pub async fn serve(shared: Arc<Shared>, addr: SocketAddr, dev_root: PathBuf, image_root: PathBuf) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind(addr).await?;
    eprintln!(
        "micthing-beam: UI on http://{addr}/ from {} (falls back to {})",
        dev_root.display(),
        image_root.display()
    );
    let _ = std::fs::write(READY_FLAG, b"");

    // A file in the dev dir wins; anything missing there (or the whole dir) falls
    // through to the image's copy. Lets you push only the files you're changing.
    let files = ServeDir::new(dev_root)
        .append_index_html_on_directories(true)
        .fallback(ServeDir::new(image_root).append_index_html_on_directories(true));
    run(listener, shared, Router::new().fallback_service(files)).await
}

async fn run(listener: tokio::net::TcpListener, shared: Arc<Shared>, files: Router) -> std::io::Result<()> {
    let api = Router::new()
        .route("/api/state", get(state))
        .route("/api/events", get(events))
        .route("/api/settings", post(settings))
        .route("/api/mic-gain", post(mic_gain))
        .route("/api/time", post(set_time))
        .route("/api/reload", post(reload))
        .with_state(shared);
    // no caching: UI files change under us while iterating
    let app = api.merge(files).layer(SetResponseHeaderLayer::overriding(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    ));
    axum::serve(listener, app).await
}

async fn state(State(shared): State<Arc<Shared>>) -> impl IntoResponse {
    let gain = *shared.mic_gain_db.lock().unwrap();
    Json(json!({
        "settings": shared.settings(),
        "micGainDb": gain,
        "audioError": shared.audio_error(),
        "levels": *shared.levels.borrow(),
        "scanAngles": crate::state::SCAN_ANGLES,
    }))
}

/// Decrements the client count when an SSE stream is dropped.
struct ClientGuard(Arc<Shared>);

impl Drop for ClientGuard {
    fn drop(&mut self) {
        self.0.clients.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

async fn events(State(shared): State<Arc<Shared>>) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    shared.clients.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    let guard = ClientGuard(shared.clone());

    let levels = WatchStream::new(shared.levels.subscribe())
        .map(|l| Event::default().event("levels").json_data(&l).expect("levels serialise"));
    let ui = BroadcastStream::new(shared.events.subscribe())
        .filter_map(|e| e.ok()) // lagged receivers just skip
        .map(|e| Event::default().event("event").json_data(&e).expect("events serialise"));
    let stream = levels.merge(ui).map(move |e| {
        let _keep = &guard;
        Ok(e)
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(5)))
}

/// Partial update: merge the posted object into the current settings.
async fn settings(State(shared): State<Arc<Shared>>, Json(patch): Json<Value>) -> Response {
    let Value::Object(patch) = patch else {
        return (StatusCode::BAD_REQUEST, "expected a JSON object").into_response();
    };
    let mut current = serde_json::to_value(shared.settings()).expect("settings serialise");
    if let Value::Object(map) = &mut current {
        map.extend(patch);
    }
    match serde_json::from_value::<Settings>(current) {
        Ok(next) => Json(shared.update_settings(|s| *s = next)).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
struct GainBody {
    db: f64,
}

async fn mic_gain(State(shared): State<Arc<Shared>>, Json(body): Json<GainBody>) -> Response {
    if !body.db.is_finite() {
        return (StatusCode::BAD_REQUEST, "db must be a number").into_response();
    }
    match crate::mic_gain::set(body.db).await {
        Ok(db) => {
            *shared.mic_gain_db.lock().unwrap() = Some(db);
            let _ = shared.events.send(crate::state::UiEvent::MicGain { db });
            Json(json!({ "db": db })).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TimeBody {
    epoch_ms: i64,
}

async fn set_time(Json(body): Json<TimeBody>) -> Response {
    let ts = libc::timespec {
        tv_sec: (body.epoch_ms.div_euclid(1000)) as libc::time_t,
        tv_nsec: (body.epoch_ms.rem_euclid(1000) * 1_000_000) as libc::c_long,
    };
    // SAFETY: plain syscall with a valid timespec pointer.
    let rc = unsafe { libc::clock_settime(libc::CLOCK_REALTIME, &ts) };
    if rc == 0 {
        StatusCode::NO_CONTENT.into_response()
    } else {
        (StatusCode::INTERNAL_SERVER_ERROR, std::io::Error::last_os_error().to_string()).into_response()
    }
}

async fn reload(State(shared): State<Arc<Shared>>) -> StatusCode {
    let _ = shared.events.send(crate::state::UiEvent::Reload);
    StatusCode::NO_CONTENT
}
