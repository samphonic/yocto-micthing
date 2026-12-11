//! micthing-beam: fixed-angle beamformer for the Car Thing's 4-mic linear array.
//!
//!   ALSA `mic` (4ch S32_LE 16 kHz, softvol gain)
//!     -> bridgething-dsp Beamformer (superdirective, or LCMV with nulls)
//!     -> x3 polyphase upsample to 48 kHz
//!     -> optional RNNoise (nnnoiseless)
//!     -> ALSA UAC2 gadget (1ch S16_LE 48 kHz)
//!
//! Angle convention (ours): degrees from broadside, **positive = up** (toward the
//! knob end when mounted knob-up). Verify with `--meter` (tap test) and `--scan`;
//! if up/down come out swapped, pass `--invert`.
//!
//! This is the runtime test tool. It's meant to grow into the daemon the UI talks to.

use std::{
    process::ExitCode,
    time::{Duration, Instant},
};

use alsa::{
    Direction, ValueOr,
    pcm::{Access, Format, HwParams, PCM},
};
use bridgething_dsp::{
    beamformer::{Design, Nulls},
    geometry::{CHANNELS, POSITION_TO_CHANNEL},
    pipeline::{Beamformer, Config},
};
use nnnoiseless::DenoiseState;

const IN_RATE: u32 = 16_000;
const OUT_RATE: u32 = 48_000;
const IN_PERIOD: usize = 256; // 16 ms
const OUT_PERIOD: i64 = 480; // 10 ms
const OUT_BUFFER: i64 = 4800; // 100 ms ceiling
const OUT_TARGET_DELAY: i64 = 960; // aim for ~20 ms queued
const OUT_HIGH_DELAY: i64 = 2400; // above ~50 ms, drop samples to catch up
const SCAN_ANGLES: [f64; 13] = [
    -90.0, -75.0, -60.0, -45.0, -30.0, -15.0, 0.0, 15.0, 30.0, 45.0, 60.0, 75.0, 90.0,
];

struct Args {
    input: String,
    output: Option<String>,
    steer: f64,
    nulls: Vec<f64>,
    design: String,
    wng_db: f64,
    denoise: bool,
    out_gain_db: f64,
    meter: bool,
    scan: bool,
    invert: bool,
    report: Duration,
}

const USAGE: &str = "\
usage: micthing-beam [options]
  --in PCM          capture PCM (default: mic)
  --out PCM|none    playback PCM (default: hw:UAC2Gadget); 'none' = analyse only
  --steer DEG       beam angle, + = up (default: 0)
  --null DEG        null angle, repeatable, max 2 (e.g. --null -60 --null -80)
  --design D        sd | ds | lcmv (default: lcmv if --null given, else sd)
  --wng DB          white-noise-gain floor for sd/lcmv (default: -6)
  --denoise         RNNoise on the 48 kHz output
  --gain DB         output gain after beamforming (default: 0)
  --meter           print per-mic levels (physical order bottom->top) twice a second
  --scan            print beam power for -90..+90 deg twice a second
  --invert          flip the angle sign if up/down come out swapped
  --report SECS     status line interval (default: 0.5; 0 = off)";

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        input: "mic".into(),
        output: Some("hw:UAC2Gadget".into()),
        steer: 0.0,
        nulls: Vec::new(),
        design: String::new(),
        wng_db: -6.0,
        denoise: false,
        out_gain_db: 0.0,
        meter: false,
        scan: false,
        invert: false,
        report: Duration::from_millis(500),
    };
    let mut it = std::env::args().skip(1);
    let num = |v: Option<String>, flag: &str| -> Result<f64, String> {
        v.ok_or(format!("{flag} needs a value"))?
            .parse::<f64>()
            .map_err(|e| format!("{flag}: {e}"))
    };
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--in" => a.input = it.next().ok_or("--in needs a value")?,
            "--out" => {
                let v = it.next().ok_or("--out needs a value")?;
                a.output = (v != "none").then_some(v);
            }
            "--steer" => a.steer = num(it.next(), "--steer")?,
            "--null" => a.nulls.push(num(it.next(), "--null")?),
            "--design" => a.design = it.next().ok_or("--design needs a value")?,
            "--wng" => a.wng_db = num(it.next(), "--wng")?,
            "--gain" => a.out_gain_db = num(it.next(), "--gain")?,
            "--denoise" => a.denoise = true,
            "--meter" => a.meter = true,
            "--scan" => a.scan = true,
            "--invert" => a.invert = true,
            "--report" => a.report = Duration::from_secs_f64(num(it.next(), "--report")?.max(0.0)),
            "-h" | "--help" => return Err(USAGE.into()),
            other => return Err(format!("unknown option {other}\n{USAGE}")),
        }
    }
    if a.nulls.len() > 2 {
        return Err("at most 2 --null angles".into());
    }
    if a.design.is_empty() {
        a.design = if a.nulls.is_empty() { "sd" } else { "lcmv" }.into();
    }
    Ok(a)
}

/// Our angle (+ = up) -> bridgething-dsp's angle.
fn dsp_angle(deg: f64, invert: bool) -> f64 {
    if invert { -deg } else { deg }
}

fn make_design(args: &Args) -> Result<Design, String> {
    let nulls: Vec<f64> = args.nulls.iter().map(|d| dsp_angle(*d, args.invert)).collect();
    match args.design.as_str() {
        "ds" => Ok(Design::DelayAndSum),
        "sd" => Ok(Design::Superdirective { wng_floor_db: args.wng_db }),
        "lcmv" => Ok(Design::Lcmv {
            wng_floor_db: args.wng_db,
            nulls: Nulls::new(&nulls),
        }),
        other => Err(format!("unknown design {other} (sd | ds | lcmv)")),
    }
}

fn beamformer(steer: f64, design: Design) -> Beamformer {
    Beamformer::new(Config {
        sample_rate_hz: IN_RATE as f64,
        steering_deg: steer,
        design,
        adaptation: None, // fixed beam: no scene tracking
        ..Config::default()
    })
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
        let db = |v: f64| 20.0 * v.max(1e-9).log10();
        let rms = if self.n > 0 { (self.sum_sq / self.n as f64).sqrt() } else { 0.0 };
        let r = (db(self.peak), db(rms));
        *self = Self::default();
        r
    }
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::from(2);
        }
    };
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("micthing-beam: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Args) -> Result<(), String> {
    let design = make_design(&args)?;
    let mut bf = beamformer(dsp_angle(args.steer, args.invert), design);
    let mut scanners: Vec<Beamformer> = if args.scan {
        SCAN_ANGLES
            .iter()
            .map(|a| beamformer(dsp_angle(*a, args.invert), Design::Superdirective { wng_floor_db: -6.0 }))
            .collect()
    } else {
        Vec::new()
    };

    let cap = open_capture(&args.input).map_err(|e| format!("open capture {}: {e}", args.input))?;
    let play = match &args.output {
        Some(name) => Some(open_playback(name).map_err(|e| format!("open playback {name}: {e}"))?),
        None => None,
    };
    eprintln!(
        "micthing-beam: {} -> {} | steer {:+.0} deg, design {}, nulls {:?}, wng {} dB, denoise {}, gain {:+} dB{}",
        args.input,
        args.output.as_deref().unwrap_or("none"),
        args.steer,
        args.design,
        args.nulls,
        args.wng_db,
        args.denoise,
        args.out_gain_db,
        if args.invert { ", inverted" } else { "" },
    );

    let cap_io = cap.io_i32().map_err(|e| e.to_string())?;
    let play_io = match &play {
        Some(p) => Some(p.io_i16().map_err(|e| e.to_string())?),
        None => None,
    };

    let out_gain = 10f32.powf(args.out_gain_db as f32 / 20.0);
    let mut inbuf = vec![0i32; IN_PERIOD * CHANNELS];
    let mut mono = Vec::with_capacity(IN_PERIOD * 2);
    let mut scan_out = Vec::with_capacity(IN_PERIOD * 2);
    let mut up = Upsample3::new();
    let mut up_buf = Vec::with_capacity(IN_PERIOD * 6);
    let mut denoiser = args.denoise.then(Denoiser::new);
    let mut dn_buf = Vec::with_capacity(IN_PERIOD * 6);
    let mut out16: Vec<i16> = Vec::with_capacity(IN_PERIOD * 6);

    let mut mic_levels: [Level; CHANNELS] = Default::default();
    let mut out_level = Level::default();
    let mut scan_levels: Vec<Level> = SCAN_ANGLES.iter().map(|_| Level::default()).collect();
    let (mut xrun_in, mut xrun_out, mut dropped, mut clipped) = (0u64, 0u64, 0u64, 0u64);
    let mut last_report = Instant::now();

    cap.start().map_err(|e| format!("start capture: {e}"))?;
    if let Some(p) = &play {
        prefill(p, play_io.as_ref().unwrap())?;
    }

    loop {
        let frames = match cap_io.readi(&mut inbuf) {
            Ok(0) => continue,
            Ok(n) => n,
            Err(e) => {
                xrun_in += 1;
                cap.recover(e.errno(), true).map_err(|e| format!("capture recover: {e}"))?;
                continue;
            }
        };
        let block = &inbuf[..frames * CHANNELS];

        if args.meter {
            for chunk in block.chunks_exact(CHANNELS) {
                for (pos, &wire) in POSITION_TO_CHANNEL.iter().enumerate() {
                    mic_levels[pos].feed(chunk[wire] as f64 / 2_147_483_648.0);
                }
            }
        }

        mono.clear();
        bf.process(block, &mut mono);

        for (scanner, level) in scanners.iter_mut().zip(scan_levels.iter_mut()) {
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

        out16.clear();
        for s in shaped {
            let v = s * out_gain;
            out_level.feed(v as f64);
            if v.abs() > 1.0 {
                clipped += 1;
            }
            out16.push((v.clamp(-1.0, 1.0) * 32_767.0) as i16);
        }

        if let (Some(p), Some(io)) = (&play, &play_io) {
            // Mic (PDM) and USB clocks drift apart. Keep the queue near OUT_TARGET_DELAY:
            // drop samples when it grows, prefill silence after an underrun.
            let mut start = 0;
            if let Ok(delay) = p.delay() {
                if delay > OUT_HIGH_DELAY {
                    let excess = (delay - OUT_TARGET_DELAY) as usize;
                    start = excess.min(out16.len());
                    dropped += start as u64;
                }
            }
            let mut rest = &out16[start..];
            while !rest.is_empty() {
                match io.writei(rest) {
                    Ok(n) => rest = &rest[n..],
                    Err(e) => {
                        xrun_out += 1;
                        p.recover(e.errno(), true).map_err(|e| format!("playback recover: {e}"))?;
                        prefill(p, io)?;
                    }
                }
            }
        }

        if !args.report.is_zero() && last_report.elapsed() >= args.report {
            last_report = Instant::now();
            let (out_pk, out_rms) = out_level.take_db();
            let mut line = format!("out {out_pk:6.1} pk {out_rms:6.1} rms dBFS");
            if args.meter {
                line.push_str(" | mics bottom->top (wire");
                for wire in POSITION_TO_CHANNEL {
                    line.push_str(&format!(" {wire}"));
                }
                line.push_str("):");
                for level in &mut mic_levels {
                    let (pk, _) = level.take_db();
                    line.push_str(&format!(" {pk:6.1}"));
                }
            }
            line.push_str(&format!(
                " | xrun in {xrun_in} out {xrun_out} dropped {dropped} clipped {clipped}"
            ));
            println!("{line}");
            if args.scan {
                let rms: Vec<f64> = scan_levels.iter_mut().map(|l| l.take_db().1).collect();
                let best = rms.iter().cloned().fold(f64::MIN, f64::max);
                for (angle, r) in SCAN_ANGLES.iter().zip(&rms) {
                    let bar = ((r - best + 20.0).max(0.0) * 2.0) as usize; // last 20 dB, 2 chars/dB
                    let mark = if (*r - best).abs() < 1e-9 { " <" } else { "" };
                    println!("  {angle:+4.0} deg {r:6.1} dB {}{mark}", "#".repeat(bar));
                }
            }
        }
    }
}

fn prefill(pcm: &PCM, io: &alsa::pcm::IO<'_, i16>) -> Result<(), String> {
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
