//! Audio thread: capture -> beamformer -> x3 upsample -> RNNoise -> UAC2.
//!
//!   ALSA `mic` (4ch S32_LE 16 kHz, softvol gain)
//!     -> bridgething-dsp Beamformer (superdirective, or LCMV with nulls)
//!     -> x3 polyphase upsample to 48 kHz
//!     -> optional RNNoise (nnnoiseless)
//!     -> ALSA UAC2 gadget (1ch S16_LE 48 kHz)
//!
//! Settings are re-read whenever `Shared::generation` changes. Levels are
//! published to `Shared::levels` about 15 times a second.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use alsa::{
    Direction, ValueOr,
    pcm::{Access, Format, HwParams, IO, PCM},
};
use bridgething_dsp::{
    beamformer::Design,
    geometry::{CHANNELS, ELEMENT_SPACING_M, POSITION_TO_CHANNEL, SPEED_OF_SOUND_M_S},
    pipeline::{Beamformer, Config},
};
use nnnoiseless::DenoiseState;

use crate::{
    settings::Settings,
    state::{Levels, SCAN_ANGLES, Shared},
};

const IN_RATE: u32 = 16_000;
const OUT_RATE: u32 = 48_000;
const IN_PERIOD: usize = 256; // 16 ms
const OUT_PERIOD: i64 = 480; // 10 ms
const OUT_BUFFER: i64 = 4800; // 100 ms ceiling
const OUT_TARGET_DELAY: i64 = 960; // aim for ~20 ms queued
const OUT_HIGH_DELAY: i64 = 2400; // above ~50 ms, drop samples to catch up
const PUBLISH_EVERY: Duration = Duration::from_millis(66);

#[derive(Clone)]
pub struct Options {
    /// capture PCM, or "fake" for a synthetic source (no hardware needed)
    pub input: String,
    /// playback PCM; None = analyse only
    pub output: Option<String>,
    /// status line interval on stdout; zero = off
    pub report: Duration,
    /// print per-mic levels in the status line
    pub meter: bool,
    /// print the scan in the status line (also computed whenever a UI client is connected)
    pub scan: bool,
}

fn beamformer(settings: &Settings, steer: f64, design: Design) -> Beamformer {
    Beamformer::new(Config {
        sample_rate_hz: IN_RATE as f64,
        steering_deg: settings.dsp_angle(steer),
        design,
        adaptation: None, // fixed beam: no scene tracking
        ..Config::default()
    })
}

fn scanners(settings: &Settings) -> Vec<Beamformer> {
    SCAN_ANGLES
        .iter()
        .map(|a| beamformer(settings, *a, Design::Superdirective { wng_floor_db: -6.0 }))
        .collect()
}

fn open_capture(name: &str) -> alsa::Result<PCM> {
    let pcm = PCM::new(name, Direction::Capture, false)?;
    {
        let hwp = HwParams::any(&pcm)?;
        hwp.set_channels(CHANNELS as u32)?;
        hwp.set_rate(IN_RATE, ValueOr::Nearest)?;
        hwp.set_format(Format::s32())?;
        hwp.set_access(Access::RWInterleaved)?;
        pcm.hw_params(&hwp)?;
    }
    Ok(pcm)
}

fn open_playback(name: &str) -> alsa::Result<PCM> {
    let pcm = PCM::new(name, Direction::Playback, false)?;
    {
        let hwp = HwParams::any(&pcm)?;
        hwp.set_channels(1)?;
        hwp.set_rate(OUT_RATE, ValueOr::Nearest)?;
        hwp.set_format(Format::s16())?;
        hwp.set_access(Access::RWInterleaved)?;
        hwp.set_period_size_near(OUT_PERIOD, ValueOr::Nearest)?;
        hwp.set_buffer_size_near(OUT_BUFFER)?;
        pcm.hw_params(&hwp)?;
    }
    {
        let swp = pcm.sw_params_current()?;
        swp.set_start_threshold(OUT_TARGET_DELAY)?;
        pcm.sw_params(&swp)?;
    }
    Ok(pcm)
}

/// taps per phase of the x3 upsampler; 48 total
const UP_K: usize = 16;

/// 16 kHz -> 48 kHz, x3 polyphase windowed-sinc low-pass (cutoff ~7.6 kHz).
struct Upsample3 {
    taps: [[f32; UP_K]; 3],
    hist: [f32; UP_K],
}

impl Upsample3 {
    fn new() -> Self {
        let n = 3 * UP_K;
        let fc = 7_600.0 / OUT_RATE as f64; // normalised to the 48 kHz rate
        let mid = (n - 1) as f64 / 2.0;
        let mut taps = [[0.0f32; UP_K]; 3];
        for m in 0..n {
            let x = m as f64 - mid;
            let sinc = if x == 0.0 {
                2.0 * fc
            } else {
                (std::f64::consts::TAU * fc * x).sin() / (std::f64::consts::PI * x)
            };
            let t = m as f64 / (n - 1) as f64;
            let blackman = 0.42 - 0.5 * (std::f64::consts::TAU * t).cos()
                + 0.08 * (2.0 * std::f64::consts::TAU * t).cos();
            // x3 makes up for the energy lost to zero-stuffing
            taps[m % 3][m / 3] = (3.0 * sinc * blackman) as f32;
        }
        Self { taps, hist: [0.0; UP_K] }
    }

    fn push(&mut self, x: f32, out: &mut Vec<f32>) {
        self.hist.copy_within(0..UP_K - 1, 1);
        self.hist[0] = x;
        for phase in &self.taps {
            out.push(phase.iter().zip(&self.hist).map(|(h, s)| h * s).sum());
        }
    }
}

/// RNNoise wants 480-sample frames in i16 scale.
struct Denoiser {
    state: Box<DenoiseState<'static>>,
    pending: Vec<f32>,
    frame_out: Vec<f32>,
}

impl Denoiser {
    fn new() -> Self {
        Self {
            state: DenoiseState::new(),
            pending: Vec::with_capacity(DenoiseState::FRAME_SIZE * 2),
            frame_out: vec![0.0; DenoiseState::FRAME_SIZE],
        }
    }

    /// `samples` in [-1, 1]; output appended in [-1, 1]. Adds one frame (10 ms) of latency.
    fn process(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        self.pending.extend(samples.iter().map(|s| s * 32_768.0));
        let n = DenoiseState::FRAME_SIZE;
        let mut used = 0;
        while self.pending.len() - used >= n {
            self.state
                .process_frame(&mut self.frame_out, &self.pending[used..used + n]);
            out.extend(self.frame_out.iter().map(|s| s / 32_768.0));
            used += n;
        }
        self.pending.drain(..used);
    }
}

#[derive(Default)]
struct Level {
    peak: f64,
    sum_sq: f64,
    n: usize,
}

impl Level {
    fn feed(&mut self, x: f64) {
        self.peak = self.peak.max(x.abs());
        self.sum_sq += x * x;
        self.n += 1;
    }

    fn take_db(&mut self) -> (f64, f64) {
        let db = |v: f64| (20.0 * v.max(1e-9).log10()).max(-120.0);
        let rms = if self.n > 0 { (self.sum_sq / self.n as f64).sqrt() } else { 0.0 };
        let r = (db(self.peak), db(rms));
        *self = Self::default();
        r
    }
}

/// Synthetic 4-mic plane wave for running without hardware: a harmonic "voice"
/// that slowly sweeps -60..+60 deg, plus a little noise. Paced to real time.
struct FakeSource {
    t: u64,
    noise: u32,
    next: Instant,
}

impl FakeSource {
    fn new() -> Self {
        Self { t: 0, noise: 0x1234_5678, next: Instant::now() }
    }

    fn read(&mut self, buf: &mut [i32]) -> usize {
        let frames = buf.len() / CHANNELS;
        let centre = (CHANNELS - 1) as f64 / 2.0;
        for f in 0..frames {
            let t = (self.t + f as u64) as f64 / IN_RATE as f64;
            let angle = (60.0 * (t * std::f64::consts::TAU / 20.0).sin()).to_radians();
            for pos in 0..CHANNELS {
                let delay = (pos as f64 - centre) * ELEMENT_SPACING_M * angle.sin() / SPEED_OF_SOUND_M_S;
                let tt = t + delay;
                let voice: f64 = [220.0, 440.0, 880.0, 1760.0]
                    .iter()
                    .map(|f0| (std::f64::consts::TAU * f0 * tt).sin() * 0.05)
                    .sum();
                self.noise ^= self.noise << 13;
                self.noise ^= self.noise >> 17;
                self.noise ^= self.noise << 5;
                let noise = (self.noise as f64 / u32::MAX as f64 - 0.5) * 0.004;
                buf[f * CHANNELS + POSITION_TO_CHANNEL[pos]] = ((voice + noise) * i32::MAX as f64) as i32;
            }
        }
        self.t += frames as u64;
        self.next += Duration::from_secs_f64(frames as f64 / IN_RATE as f64);
        if let Some(wait) = self.next.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        frames
    }
}

enum Capture {
    Alsa(PCM),
    Fake(FakeSource),
}

pub fn run(shared: Arc<Shared>, opts: Options) -> Result<(), String> {
    let mut capture = if opts.input == "fake" {
        Capture::Fake(FakeSource::new())
    } else {
        let pcm = open_capture(&opts.input).map_err(|e| format!("open capture {}: {e}", opts.input))?;
        pcm.start().map_err(|e| format!("start capture: {e}"))?;
        Capture::Alsa(pcm)
    };
    let play = match &opts.output {
        Some(name) => Some(open_playback(name).map_err(|e| format!("open playback {name}: {e}"))?),
        None => None,
    };
    let play_io = match &play {
        Some(p) => Some(p.io_i16().map_err(|e| e.to_string())?),
        None => None,
    };
    if let (Some(p), Some(io)) = (&play, &play_io) {
        prefill(p, io)?;
    }
    shared.set_audio_error(None);

    let mut settings = shared.settings();
    let mut seen_gen = shared.generation();
    let mut bf = beamformer(&settings, settings.steer, settings.design());
    let mut scan: Vec<Beamformer> = Vec::new();
    let mut denoiser = settings.denoise.then(Denoiser::new);
    log_settings(&opts, &settings);

    let mut inbuf = vec![0i32; IN_PERIOD * CHANNELS];
    let mut mono = Vec::with_capacity(IN_PERIOD * 2);
    let mut scan_out = Vec::with_capacity(IN_PERIOD * 2);
    let mut up = Upsample3::new();
    let mut up_buf = Vec::with_capacity(IN_PERIOD * 6);
    let mut dn_buf = Vec::with_capacity(IN_PERIOD * 6);
    let mut out16: Vec<i16> = Vec::with_capacity(IN_PERIOD * 6);

    let mut mic_levels: [Level; CHANNELS] = Default::default();
    let mut out_level = Level::default();
    let mut scan_levels: Vec<Level> = SCAN_ANGLES.iter().map(|_| Level::default()).collect();
    let mut stats = Levels::default();
    let mut last_publish = Instant::now();
    let mut last_report = Instant::now();
    let mut report_mics = [0.0; CHANNELS];

    loop {
        // settings changed (web UI, mute button)? rebuild what depends on them
        let generation = shared.generation();
        if generation != seen_gen {
            seen_gen = generation;
            let next = shared.settings();
            if (next.steer, &next.nulls, next.design, next.wng_db, next.invert)
                != (settings.steer, &settings.nulls, settings.design, settings.wng_db, settings.invert)
            {
                bf = beamformer(&next, next.steer, next.design());
            }
            if next.invert != settings.invert && !scan.is_empty() {
                scan = scanners(&next);
            }
            if next.denoise != settings.denoise {
                denoiser = next.denoise.then(Denoiser::new);
            }
            settings = next;
            log_settings(&opts, &settings);
        }

        let frames = match &mut capture {
            Capture::Fake(f) => f.read(&mut inbuf),
            Capture::Alsa(pcm) => match pcm.io_i32().and_then(|io| io.readi(&mut inbuf)) {
                Ok(0) => continue,
                Ok(n) => n,
                Err(e) => {
                    stats.xrun_in += 1;
                    pcm.recover(e.errno(), true).map_err(|e| format!("capture recover: {e}"))?;
                    continue;
                }
            },
        };
        let block = &inbuf[..frames * CHANNELS];

        for chunk in block.chunks_exact(CHANNELS) {
            for (pos, &wire) in POSITION_TO_CHANNEL.iter().enumerate() {
                mic_levels[pos].feed(chunk[wire] as f64 / 2_147_483_648.0);
            }
        }

        mono.clear();
        bf.process(block, &mut mono);

        // the scan costs 13 extra beamformers; only run it while someone looks
        let scanning = opts.scan || shared.scan_wanted();
        if scanning && scan.is_empty() {
            scan = scanners(&settings);
        } else if !scanning && !scan.is_empty() {
            scan.clear();
        }
        for (scanner, level) in scan.iter_mut().zip(scan_levels.iter_mut()) {
            scan_out.clear();
            scanner.process(block, &mut scan_out);
            scan_out.iter().for_each(|s| level.feed(*s as f64));
        }

        up_buf.clear();
        mono.iter().for_each(|s| up.push(*s, &mut up_buf));
        let shaped: &[f32] = match denoiser.as_mut() {
            Some(d) => {
                dn_buf.clear();
                d.process(&up_buf, &mut dn_buf);
                &dn_buf
            }
            None => &up_buf,
        };

        let out_gain = if settings.muted { 0.0 } else { 10f32.powf(settings.out_gain_db as f32 / 20.0) };
        out16.clear();
        for s in shaped {
            let v = s * out_gain;
            out_level.feed(v as f64);
            if v.abs() > 1.0 {
                stats.clipped += 1;
            }
            out16.push((v.clamp(-1.0, 1.0) * 32_767.0) as i16);
        }

        if let (Some(p), Some(io)) = (&play, &play_io) {
            write_out(p, io, &out16, &mut stats)?;
        }

        if last_publish.elapsed() >= PUBLISH_EVERY {
            last_publish = Instant::now();
            for (i, level) in mic_levels.iter_mut().enumerate() {
                stats.mics_db[i] = level.take_db().0;
            }
            (stats.out_peak_db, stats.out_rms_db) = out_level.take_db();
            stats.scan_db = if scan.is_empty() {
                Vec::new()
            } else {
                scan_levels.iter_mut().map(|l| l.take_db().1).collect()
            };
            report_mics = stats.mics_db;
            shared.levels.send_replace(stats.clone());
        }

        if !opts.report.is_zero() && last_report.elapsed() >= opts.report {
            last_report = Instant::now();
            print_report(&opts, &stats, &report_mics);
        }
    }
}

/// Mic (PDM) and USB clocks drift apart. Keep the queue near OUT_TARGET_DELAY: drop
/// samples when it grows (also what happens while the host isn't recording), and
/// prefill silence after an underrun.
fn write_out(p: &PCM, io: &IO<'_, i16>, out16: &[i16], stats: &mut Levels) -> Result<(), String> {
    let mut start = 0;
    if let Ok(delay) = p.delay()
        && delay > OUT_HIGH_DELAY
    {
        let excess = (delay - OUT_TARGET_DELAY) as usize;
        start = excess.min(out16.len());
        stats.dropped += start as u64;
    }
    let mut rest = &out16[start..];
    while !rest.is_empty() {
        match io.writei(rest) {
            Ok(n) => rest = &rest[n..],
            Err(e) => {
                stats.xrun_out += 1;
                p.recover(e.errno(), true).map_err(|e| format!("playback recover: {e}"))?;
                prefill(p, io)?;
            }
        }
    }
    Ok(())
}

fn prefill(pcm: &PCM, io: &IO<'_, i16>) -> Result<(), String> {
    let silence = vec![0i16; OUT_TARGET_DELAY as usize];
    let mut rest = &silence[..];
    while !rest.is_empty() {
        match io.writei(rest) {
            Ok(n) => rest = &rest[n..],
            Err(e) => pcm.recover(e.errno(), true).map_err(|e| format!("prefill: {e}"))?,
        }
    }
    Ok(())
}

fn log_settings(opts: &Options, s: &Settings) {
    eprintln!(
        "micthing-beam: {} -> {} | steer {:+.0} deg, design {:?}, nulls {:?}, wng {} dB, denoise {}, gain {:+} dB{}{}",
        opts.input,
        opts.output.as_deref().unwrap_or("none"),
        s.steer,
        s.design,
        s.nulls,
        s.wng_db,
        s.denoise,
        s.out_gain_db,
        if s.invert { ", inverted" } else { "" },
        if s.muted { ", MUTED" } else { "" },
    );
}

fn print_report(opts: &Options, stats: &Levels, mics: &[f64; CHANNELS]) {
    let mut line = format!("out {:6.1} pk {:6.1} rms dBFS", stats.out_peak_db, stats.out_rms_db);
    if opts.meter {
        line.push_str(" | mics bottom->top (wire");
        for wire in POSITION_TO_CHANNEL {
            line.push_str(&format!(" {wire}"));
        }
        line.push_str("):");
        for pk in mics {
            line.push_str(&format!(" {pk:6.1}"));
        }
    }
    line.push_str(&format!(
        " | xrun in {} out {} dropped {} clipped {}",
        stats.xrun_in, stats.xrun_out, stats.dropped, stats.clipped
    ));
    println!("{line}");
    if opts.scan && !stats.scan_db.is_empty() {
        let best = stats.scan_db.iter().cloned().fold(f64::MIN, f64::max);
        for (angle, r) in SCAN_ANGLES.iter().zip(&stats.scan_db) {
            let bar = ((r - best + 20.0).max(0.0) * 2.0) as usize; // last 20 dB, 2 chars/dB
            let mark = if (*r - best).abs() < 1e-9 { " <" } else { "" };
            println!("  {angle:+4.0} deg {r:6.1} dB {}{mark}", "#".repeat(bar));
        }
    }
}
