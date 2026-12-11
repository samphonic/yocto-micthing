//! Beam settings: shared by CLI flags, the persisted JSON file and the web API.

use std::path::Path;

use bridgething_dsp::beamformer::{Design, Nulls};
use serde::{Deserialize, Serialize};

pub const MAX_NULLS: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DesignKind {
    /// superdirective
    Sd,
    /// delay-and-sum
    Ds,
    /// LCMV: superdirective + nulls
    Lcmv,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// beam angle, degrees from broadside, + = up
    pub steer: f64,
    /// null angles (only used by Lcmv), same convention
    pub nulls: Vec<f64>,
    pub design: DesignKind,
    /// white-noise-gain floor for sd / lcmv
    pub wng_db: f64,
    pub denoise: bool,
    /// gain after the beamformer
    pub out_gain_db: f64,
    /// send silence to USB (the device's mute button toggles this)
    pub muted: bool,
    /// flip the angle sign (if up/down come out swapped)
    pub invert: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            steer: 0.0,
            nulls: vec![-55.0],
            design: DesignKind::Lcmv,
            wng_db: -6.0,
            denoise: true,
            out_gain_db: 0.0,
            muted: false,
            invert: false,
        }
    }
}

impl Settings {
    /// Clamp to sane ranges so a bad request or file can't produce a broken beam.
    pub fn sanitized(mut self) -> Self {
        let angle = |a: f64| if a.is_finite() { a.clamp(-90.0, 90.0) } else { 0.0 };
        self.steer = angle(self.steer);
        self.nulls.truncate(MAX_NULLS);
        self.nulls.iter_mut().for_each(|n| *n = angle(*n));
        self.wng_db = if self.wng_db.is_finite() { self.wng_db.clamp(-30.0, 10.0) } else { -6.0 };
        self.out_gain_db = if self.out_gain_db.is_finite() { self.out_gain_db.clamp(-20.0, 30.0) } else { 0.0 };
        self
    }

    /// Our angle (+ = up) -> bridgething-dsp's angle.
    pub fn dsp_angle(&self, deg: f64) -> f64 {
        if self.invert { -deg } else { deg }
    }

    /// The design actually used: LCMV without nulls is just superdirective.
    pub fn design(&self) -> Design {
        match self.design {
            DesignKind::Ds => Design::DelayAndSum,
            DesignKind::Lcmv if !self.nulls.is_empty() => {
                let nulls: Vec<f64> = self.nulls.iter().map(|n| self.dsp_angle(*n)).collect();
                Design::Lcmv { wng_floor_db: self.wng_db, nulls: Nulls::new(&nulls) }
            }
            DesignKind::Sd | DesignKind::Lcmv => Design::Superdirective { wng_floor_db: self.wng_db },
        }
    }

    pub fn load(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        match serde_json::from_str::<Self>(&text) {
            Ok(s) => Some(s.sanitized()),
            Err(e) => {
                eprintln!("micthing-beam: ignoring {}: {e}", path.display());
                None
            }
        }
    }

    /// Atomic write (tmp + rename) so a power cut can't leave a half-written file.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(tmp, path)
    }
}
