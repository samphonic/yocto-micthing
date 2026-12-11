//! micthing-beam: the MicThing daemon.
//!
//! - audio: fixed-angle beamformer for the Car Thing's 4-mic linear array -> USB (see audio.rs)
//! - with `--serve`: the on-device web UI and its API (web.rs), front-panel buttons and knob
//!   (input.rs), and settings persisted to `--settings` (state.rs)
//!
//! Angle convention: degrees from broadside, **positive = up** (toward the knob end when
//! mounted knob-up). Verify with `--meter` (tap test) and `--scan`; `--invert` flips it.

mod audio;
mod input;
mod mic_gain;
mod settings;
mod state;
mod web;

use std::{net::SocketAddr, path::PathBuf, process::ExitCode, sync::Arc, time::Duration};

use settings::{DesignKind, Settings};
use state::Shared;

const USAGE: &str = "\
usage: micthing-beam [options]
 beam (initial values; a --settings file, once saved, wins over these):
  --steer DEG       beam angle, + = up (default: 0)
  --null DEG        null angle, repeatable, max 2 (e.g. --null -60 --null -80)
  --design D        sd | ds | lcmv (default: lcmv if --null given, else sd)
  --wng DB          white-noise-gain floor for sd/lcmv (default: -6)
  --denoise         RNNoise on the 48 kHz output
  --gain DB         output gain after beamforming (default: 0)
  --invert          flip the angle sign if up/down come out swapped
 audio:
  --in PCM|fake     capture PCM (default: mic); 'fake' = synthetic source, no hardware
  --out PCM|none    playback PCM (default: hw:UAC2Gadget); 'none' = analyse only
 status:
  --report SECS     status line interval (default: 0.5; 0 = off)
  --meter           per-mic levels (physical order bottom->top) in the status line
  --scan            beam power for -90..+90 deg in the status line
 daemon:
  --serve ADDR      run the web UI + API + buttons on ADDR (e.g. 0.0.0.0:8080)
  --settings FILE   load settings from / save UI changes to FILE
  --ui-dev DIR      UI files that override the image's (default: /var/lib/micthing/ui-dev)
  --ui DIR          the image's UI files (default: /usr/share/micthing/ui)";

struct Args {
    beam: Settings,
    audio: audio::Options,
    serve: Option<SocketAddr>,
    settings_path: Option<PathBuf>,
    ui_dev: PathBuf,
    ui: PathBuf,
}

fn parse_args() -> Result<Args, String> {
    let mut beam = Settings { nulls: Vec::new(), denoise: false, ..Settings::default() };
    let mut design: Option<DesignKind> = None;
    let mut a = Args {
        beam: Settings::default(),
        audio: audio::Options {
            input: "mic".into(),
            output: Some("hw:UAC2Gadget".into()),
            report: Duration::from_millis(500),
            meter: false,
            scan: false,
        },
        serve: None,
        settings_path: None,
        ui_dev: "/var/lib/micthing/ui-dev".into(),
        ui: "/usr/share/micthing/ui".into(),
    };
    let mut it = std::env::args().skip(1);
    let num = |v: Option<String>, flag: &str| -> Result<f64, String> {
        v.ok_or(format!("{flag} needs a value"))?
            .parse::<f64>()
            .map_err(|e| format!("{flag}: {e}"))
    };
    let val = |v: Option<String>, flag: &str| v.ok_or(format!("{flag} needs a value"));
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--in" => a.audio.input = val(it.next(), "--in")?,
            "--out" => {
                let v = val(it.next(), "--out")?;
                a.audio.output = (v != "none").then_some(v);
            }
            "--steer" => beam.steer = num(it.next(), "--steer")?,
            "--null" => beam.nulls.push(num(it.next(), "--null")?),
            "--design" => {
                design = Some(match val(it.next(), "--design")?.as_str() {
                    "sd" => DesignKind::Sd,
                    "ds" => DesignKind::Ds,
                    "lcmv" => DesignKind::Lcmv,
                    other => return Err(format!("unknown design {other} (sd | ds | lcmv)")),
                })
            }
            "--wng" => beam.wng_db = num(it.next(), "--wng")?,
            "--gain" => beam.out_gain_db = num(it.next(), "--gain")?,
            "--denoise" => beam.denoise = true,
            "--invert" => beam.invert = true,
            "--meter" => a.audio.meter = true,
            "--scan" => a.audio.scan = true,
            "--report" => a.audio.report = Duration::from_secs_f64(num(it.next(), "--report")?.max(0.0)),
            "--serve" => {
                a.serve = Some(val(it.next(), "--serve")?.parse().map_err(|e| format!("--serve: {e}"))?)
            }
            "--settings" => a.settings_path = Some(val(it.next(), "--settings")?.into()),
            "--ui-dev" => a.ui_dev = val(it.next(), "--ui-dev")?.into(),
            "--ui" => a.ui = val(it.next(), "--ui")?.into(),
            "-h" | "--help" => return Err(USAGE.into()),
            other => return Err(format!("unknown option {other}\n{USAGE}")),
        }
    }
    if beam.nulls.len() > settings::MAX_NULLS {
        return Err(format!("at most {} --null angles", settings::MAX_NULLS));
    }
    beam.design = design.unwrap_or(if beam.nulls.is_empty() { DesignKind::Sd } else { DesignKind::Lcmv });
    a.beam = beam.sanitized();
    Ok(a)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::from(2);
        }
    };

    let beam = match &args.settings_path {
        Some(path) => Settings::load(path).unwrap_or(args.beam),
        None => args.beam,
    };
    let shared = Arc::new(Shared::new(beam, args.settings_path.clone()));

    let Some(addr) = args.serve else {
        // plain CLI: just the audio loop
        return match audio::run(shared, args.audio) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("micthing-beam: {e}");
                ExitCode::FAILURE
            }
        };
    };

    // daemon: audio on its own thread (blocking ALSA), everything else on tokio.
    // Audio problems (no UAC2 card yet, gadget rebuilt, ...) are retried here and
    // shown in the UI, rather than taking the UI down with them.
    let audio_shared = shared.clone();
    let audio = std::thread::Builder::new()
        .name("audio".into())
        .spawn(move || -> Result<(), String> {
            loop {
                if let Err(e) = audio::run(audio_shared.clone(), args.audio.clone()) {
                    eprintln!("micthing-beam: audio: {e}; retrying in 2 s");
                    audio_shared.set_audio_error(Some(e));
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        })
        .expect("spawn audio thread");

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("tokio runtime");
    let result = rt.block_on(async move {
        match mic_gain::get().await {
            Ok(db) => *shared.mic_gain_db.lock().unwrap() = Some(db),
            Err(e) => eprintln!("micthing-beam: mic gain unavailable: {e}"),
        }
        tokio::spawn(input::listen(shared.clone()));
        let saver = shared.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            loop {
                tick.tick().await;
                saver.save_if_dirty();
            }
        });
        let audio_done = tokio::task::spawn_blocking(move || audio.join());
        tokio::select! {
            r = web::serve(shared.clone(), addr, args.ui_dev, args.ui) => r.map_err(|e| format!("web: {e}")),
            r = audio_done => match r {
                Ok(Ok(Ok(()))) => Ok(()),
                Ok(Ok(Err(e))) => Err(e),
                _ => Err("audio thread panicked".into()),
            },
        }
        .inspect(|_| shared.save_if_dirty())
        .inspect_err(|_| shared.save_if_dirty())
    });
    let _ = std::fs::remove_file(web::READY_FLAG);
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("micthing-beam: {e}");
            ExitCode::FAILURE
        }
    }
}
