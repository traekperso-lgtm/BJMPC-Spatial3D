//! Moteur temps réel. `process` n’alloue pas, ne verrouille pas, n’appelle pas le système.
//! Tous les tampons sont réservés dans `Engine::new`.

use crate::hrtf::HrtfTable;
use crate::layout::{channel_position, default_mask, ChannelId, Layout};
use crate::math::{HEAD_RADIUS, SPEED_OF_SOUND};
use crate::params::{EngineParams, ObjectPose, ParamMailbox, MAX_OBJECTS};
use crate::simd::fir_dot;
use crate::vbap::Panner;
use std::sync::Arc;

pub const MAX_BLOCK: usize = 256;
pub const MAX_TAPS: usize = 768;
const HIST: usize = MAX_TAPS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputKind {
    Headphones,
    Speakers,
}

pub struct EngineConfig {
    pub sample_rate: f32,
    pub input_channels: usize,
    pub output: OutputKind,
    pub layout: Option<Layout>,
    pub max_block: usize,
    pub ambisonics: bool,
}

struct Voice {
    hist: [f32; HIST],
    w: usize,
    hrir_l: [f32; MAX_TAPS],
    hrir_r: [f32; MAX_TAPS],
    taps: usize,
    air_z: f32,
    delay_l: [f32; 64],
    delay_r: [f32; 64],
    dw_l: usize,
    dw_r: usize,
    last_az: f32,
    last_el: f32,
    last_dist: f32,
    primed: bool,
}

impl Voice {
    fn new() -> Self {
        Self {
            hist: [0.0; HIST],
            w: 0,
            hrir_l: [0.0; MAX_TAPS],
            hrir_r: [0.0; MAX_TAPS],
            taps: 0,
            air_z: 0.0,
            delay_l: [0.0; 64],
            delay_r: [0.0; 64],
            dw_l: 0,
            dw_r: 0,
            last_az: f32::NAN,
            last_el: f32::NAN,
            last_dist: f32::NAN,
            primed: false,
        }
    }
}

pub struct Engine {
    fs: f32,
    in_ch: usize,
    out_ch: usize,
    kind: OutputKind,
    max_block: usize,
    hrtf: Option<HrtfTable>,
    panner: Option<Panner>,
    layout: Option<Layout>,
    voices: [Voice; MAX_OBJECTS],
    params: Arc<ParamMailbox>,
    local: EngineParams,
    speaker_gain: Vec<f32>,
    pan_tmp: Vec<f32>,
    pan_out: Vec<f32>,
    ambi: Option<AmbisonicState>,
    lim_env: f32,
    limit_on: bool,
}

struct AmbisonicState {
    dirs: [(f32, f32); 12],
    weights: [[f32; 9]; 12],
    in_ch: usize,
}

impl Engine {
    pub fn new(cfg: EngineConfig) -> Result<Self, String> {
        if cfg.ambisonics {
            if crate::ambisonics::ambisonic_order(cfg.input_channels).is_none() {
                return Err("Ambisonique : 4, 9 ou 16 canaux AmbiX attendus".into());
            }
        } else if cfg.input_channels == 0 || cfg.input_channels > MAX_OBJECTS {
            return Err("nombre de canaux d’entrée hors limites (1..=16)".into());
        }
        if cfg.max_block == 0 || cfg.max_block > MAX_BLOCK {
            return Err("taille de bloc hors limites".into());
        }
        let (kind, out_ch, layout, panner, hrtf) = match cfg.output {
            OutputKind::Headphones => {
                let table = HrtfTable::kemar()
                    .map_err(|e| e.to_string())?
                    .resampled(cfg.sample_rate);
                if table.taps > MAX_TAPS {
                    return Err("HRTF trop longue pour le moteur".into());
                }
                (OutputKind::Headphones, 2, None, None, Some(table))
            }
            OutputKind::Speakers => {
                let layout = cfg
                    .layout
                    .clone()
                    .ok_or_else(|| "disposition d’enceintes manquante".to_string())?;
                let n = layout.speakers.len();
                if n == 0 {
                    return Err("disposition vide".into());
                }
                let panner = Panner::new(&layout);
                (OutputKind::Speakers, n, Some(layout), Some(panner), None)
            }
        };
        let mut eng = Self {
            fs: cfg.sample_rate,
            in_ch: cfg.input_channels,
            out_ch,
            kind,
            max_block: cfg.max_block,
            hrtf,
            panner,
            layout,
            voices: std::array::from_fn(|_| Voice::new()),
            params: Arc::new(ParamMailbox::new()),
            local: EngineParams::default(),
            speaker_gain: vec![0.0; 32 * MAX_OBJECTS],
            pan_tmp: vec![0.0; 64],
            pan_out: vec![0.0; 32],
            ambi: None,
            lim_env: 1.0,
            limit_on: true,
        };
        if cfg.ambisonics {
            eng.enable_ambisonics()?;
        } else {
            eng.seed_bed_poses();
        }
        Ok(eng)
    }

    pub fn enable_ambisonics(&mut self) -> Result<(), String> {
        let order = crate::ambisonics::ambisonic_order(self.in_ch)
            .ok_or_else(|| "ordre ambisonique inconnu".to_string())?;
        let decoded = crate::ambisonics::decode_directions(self.in_ch, order.min(2));
        let mut state = AmbisonicState {
            dirs: [(0.0, 0.0); 12],
            weights: [[0.0; 9]; 12],
            in_ch: self.in_ch,
        };
        let mut p = EngineParams::default();
        p.object_count = 12;
        for (k, d) in decoded.iter().enumerate() {
            state.dirs[k] = (d.az, d.el);
            for c in 0..d.weights.len().min(9) {
                state.weights[k][c] = d.weights[c];
            }
            p.objects[k] = ObjectPose {
                azimuth_deg: d.az,
                elevation_deg: d.el,
                distance_m: 2.5,
                gain: 1.0,
                mute: false,
            };
        }
        self.ambi = Some(state);
        self.params.publish(&p);
        self.local = p;
        self.refresh_gains();
        Ok(())
    }

    pub fn mailbox(&self) -> Arc<ParamMailbox> {
        Arc::clone(&self.params)
    }

    pub fn output_channels(&self) -> usize {
        self.out_ch
    }

    pub fn input_channels(&self) -> usize {
        self.in_ch
    }

    pub fn sample_rate(&self) -> f32 {
        self.fs
    }

    pub fn algorithmic_latency_frames(&self) -> usize {
        0
    }

    /// Place chaque canal d’entrée comme source ITU du lit.
    pub fn seed_bed_poses(&mut self) {
        let mask = default_mask(self.in_ch);
        let mut p = EngineParams::default();
        p.object_count = self.in_ch as u32;
        p.master_gain = 1.0;
        for i in 0..self.in_ch {
            let id = ChannelId::from_i32(i as i32);
            // L’ordre WAV 5.1/7.1 suit le masque, pas l’index brut si on a fourni un layout d’entrée.
            let cid = if mask != 0 {
                nth_channel(mask, i).unwrap_or(id)
            } else {
                id
            };
            if let Some((az, el, lfe)) = channel_position(cid, mask) {
                p.objects[i] = ObjectPose {
                    azimuth_deg: az,
                    elevation_deg: el,
                    distance_m: 2.5,
                    gain: if lfe { 0.5 } else { 1.0 },
                    mute: false,
                };
            } else {
                p.objects[i] = ObjectPose {
                    azimuth_deg: 0.0,
                    elevation_deg: 0.0,
                    distance_m: 2.5,
                    gain: 1.0,
                    mute: false,
                };
            }
        }
        self.params.publish(&p);
        self.local = p;
        self.refresh_gains();
    }

    /// Le limiteur interne reste actif pour la CLI. L’application Windows a déjà le sien.
    pub fn set_limiter(&mut self, on: bool) {
        self.limit_on = on;
        if !on {
            self.lim_env = 1.0;
        }
    }

    pub fn set_poses(&mut self, poses: &[ObjectPose]) {
        let mut p = self.params.load();
        p.object_count = poses.len().min(MAX_OBJECTS) as u32;
        for (i, pose) in poses.iter().take(MAX_OBJECTS).enumerate() {
            p.objects[i] = *pose;
        }
        self.params.publish(&p);
        self.local = p;
        self.refresh_gains();
    }

    fn refresh_gains(&mut self) {
        if let (Some(panner), Some(_)) = (&self.panner, &self.layout) {
            let o = self.out_ch;
            let nsrc = (self.local.object_count as usize).min(MAX_OBJECTS);
            if self.pan_tmp.len() < panner.point_count() {
                return;
            }
            for i in 0..nsrc {
                let pose = self.local.objects[i];
                if pose.mute {
                    self.pan_out[..o].fill(0.0);
                } else {
                    panner.gains_into(
                        pose.azimuth_deg,
                        pose.elevation_deg,
                        &mut self.pan_out,
                        &mut self.pan_tmp,
                    );
                }
                let dist_g = distance_gain(pose.distance_m) * pose.gain;
                for s in 0..o {
                    self.speaker_gain[s * MAX_OBJECTS + i] =
                        self.pan_out.get(s).copied().unwrap_or(0.0) * dist_g;
                }
            }
        }
    }

    /// `input` et `output` : trames entrelacées. `frames` ≤ max_block.
    /// Aucune allocation, aucun verrou, aucun appel système.
    pub fn process(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        let frames = frames.min(self.max_block);
        let in_ch = self.in_ch;
        let out_ch = self.out_ch;
        if input.len() < frames * in_ch || output.len() < frames * out_ch {
            return;
        }
        self.local = self.params.try_load(self.local);
        if self.ambi.is_some() {
            self.process_ambisonics(input, output, frames);
        } else {
            match self.kind {
                OutputKind::Headphones => self.process_binaural(input, output, frames),
                OutputKind::Speakers => self.process_speakers(input, output, frames),
            }
        }
        let g = self.local.master_gain;
        if (g - 1.0).abs() > 1e-8 {
            for s in output[..frames * out_ch].iter_mut() {
                *s *= g;
            }
        }
        if self.limit_on {
            self.limit(output, frames, out_ch);
        }
    }

    fn process_binaural(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        let in_ch = self.in_ch;
        let nobj = (self.local.object_count as usize).min(in_ch).min(MAX_OBJECTS);
        output[..frames * 2].fill(0.0);
        for i in 0..nobj {
            let pose = self.local.objects[i];
            if pose.mute {
                continue;
            }
            self.ensure_hrir(i, pose);
            let dist_g = distance_gain(pose.distance_m) * pose.gain;
            let air_a = air_coeff(pose.distance_m, self.fs);
            let (extra_l, extra_r, ild_l, ild_r) = near_field(pose, self.fs);
            let taps = self.voices[i].taps;
            for n in 0..frames {
                let mut x = input[n * in_ch + i] * dist_g;
                // absorption de l’air : passe-bas dont la coupure baisse avec la distance
                let z = &mut self.voices[i].air_z;
                *z += air_a * (x - *z);
                x = *z;
                let v = &mut self.voices[i];
                v.hist[v.w] = x;
                let mut win_l = [0.0f32; MAX_TAPS];
                let mut win_r = [0.0f32; MAX_TAPS];
                for k in 0..taps {
                    let idx = (v.w + HIST - k) % HIST;
                    win_l[k] = v.hist[idx];
                    win_r[k] = v.hist[idx];
                }
                let mut yl = fir_dot(&v.hrir_l[..taps], &win_l[..taps]) * ild_l;
                let mut yr = fir_dot(&v.hrir_r[..taps], &win_r[..taps]) * ild_r;
                yl = fractional_delay(&mut v.delay_l, &mut v.dw_l, yl, extra_l);
                yr = fractional_delay(&mut v.delay_r, &mut v.dw_r, yr, extra_r);
                v.w = (v.w + 1) % HIST;
                output[n * 2] += yl;
                output[n * 2 + 1] += yr;
            }
        }
        let _ = SPEED_OF_SOUND;
        let _ = HEAD_RADIUS;
    }

    fn ensure_hrir(&mut self, i: usize, pose: ObjectPose) {
        let v = &self.voices[i];
        if v.primed
            && (v.last_az - pose.azimuth_deg).abs() < 0.05
            && (v.last_el - pose.elevation_deg).abs() < 0.05
            && (v.last_dist - pose.distance_m).abs() < 0.01
        {
            return;
        }
        if let Some(table) = &self.hrtf {
            let taps = table.taps.min(MAX_TAPS);
            table.hrir_into(
                pose.azimuth_deg,
                pose.elevation_deg,
                &mut self.voices[i].hrir_l,
                &mut self.voices[i].hrir_r,
            );
            self.voices[i].taps = taps;
            self.voices[i].last_az = pose.azimuth_deg;
            self.voices[i].last_el = pose.elevation_deg;
            self.voices[i].last_dist = pose.distance_m;
            self.voices[i].primed = true;
        }
    }

    fn process_speakers(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        self.refresh_gains();
        let in_ch = self.in_ch;
        let out_ch = self.out_ch;
        output[..frames * out_ch].fill(0.0);
        for n in 0..frames {
            for s in 0..out_ch {
                let mut acc = 0.0;
                for i in 0..in_ch {
                    acc += self.speaker_gain[s * MAX_OBJECTS + i] * input[n * in_ch + i];
                }
                output[n * out_ch + s] = acc;
            }
        }
    }

    fn process_ambisonics(&mut self, input: &[f32], output: &mut [f32], frames: usize) {
        let ambi = self.ambi.as_ref().unwrap();
        let in_ch = ambi.in_ch.min(9);
        let mut decoded = [0.0f32; MAX_BLOCK * 12];
        for n in 0..frames {
            for k in 0..12 {
                let mut s = 0.0;
                for c in 0..in_ch {
                    s += ambi.weights[k][c] * input[n * self.in_ch + c];
                }
                decoded[n * 12 + k] = s;
            }
        }
        let saved_in = self.in_ch;
        self.in_ch = 12;
        match self.kind {
            OutputKind::Headphones => self.process_binaural(&decoded[..frames * 12], output, frames),
            OutputKind::Speakers => {
                self.refresh_gains();
                let out_ch = self.out_ch;
                output[..frames * out_ch].fill(0.0);
                for n in 0..frames {
                    for s in 0..out_ch {
                        let mut acc = 0.0;
                        for i in 0..12 {
                            acc += self.speaker_gain[s * MAX_OBJECTS + i] * decoded[n * 12 + i];
                        }
                        output[n * out_ch + s] = acc;
                    }
                }
            }
        }
        self.in_ch = saved_in;
    }

    fn limit(&mut self, output: &mut [f32], frames: usize, ch: usize) {
        let thr = 0.97f32;
        let rel = 1.0 - (-1.0 / (0.080 * self.fs)).exp();
        for n in 0..frames {
            let mut pk = 0.0f32;
            for c in 0..ch {
                pk = pk.max(output[n * ch + c].abs());
            }
            let req = if pk > thr { thr / pk } else { 1.0 };
            if req < self.lim_env {
                self.lim_env = req;
            } else {
                self.lim_env += (req - self.lim_env) * rel;
            }
            for c in 0..ch {
                output[n * ch + c] *= self.lim_env;
            }
        }
    }
}

fn nth_channel(mask: u32, n: usize) -> Option<ChannelId> {
    let mut seen = 0;
    for id in 0..32 {
        if (mask >> id) & 1 == 1 {
            if seen == n {
                return Some(ChannelId::from_i32(id));
            }
            seen += 1;
        }
    }
    None
}

fn distance_gain(dist_m: f32) -> f32 {
    // Unité à la distance d’écoute par défaut (2,5 m), comme l’ancien rendu hôte :
    // ±6 dB, borné. La référence 1,5 m atténuait tout le lit placé à 2,5 m de 4,4 dB.
    let d = dist_m.clamp(0.15, 40.0);
    (crate::layout::DEFAULT_DIST / d).clamp(0.5, 2.0)
}

/// Coupure du passe-bas : ~20 kHz à 1 m, plus sombre au loin. Approximation ISO 9613-1
/// (l’absorption croît avec la fréquence et la distance), assez légère pour le temps réel.
fn air_coeff(dist_m: f32, fs: f32) -> f32 {
    let d = dist_m.max(0.15);
    let fc = (20_000.0 * (-(d - 1.0).max(0.0) / 28.0).exp()).clamp(2500.0, 20_000.0);
    1.0 - (-2.0 * std::f32::consts::PI * fc / fs).exp()
}

fn near_field(pose: ObjectPose, fs: f32) -> (f32, f32, f32, f32) {
    let d = pose.distance_m.max(HEAD_RADIUS + 0.02);
    let scale = (1.0 + HEAD_RADIUS / d).min(1.45);
    let az = pose.azimuth_deg.to_radians();
    let itd = (HEAD_RADIUS / SPEED_OF_SOUND) * (az.sin().abs() + az.abs().min(std::f32::consts::FRAC_PI_2)) * scale;
    let extra = (itd * (scale - 1.0) * fs).clamp(0.0, 24.0);
    let side = az.sin(); // + = gauche
    let boost = 1.0 + 0.45 * (1.0 - (d / 1.2).min(1.0)) * side.abs();
    let (ild_l, ild_r) = if side >= 0.0 {
        (boost, 1.0 / boost.sqrt())
    } else {
        (1.0 / boost.sqrt(), boost)
    };
    if side >= 0.0 {
        (0.0, extra, ild_l, ild_r)
    } else {
        (extra, 0.0, ild_l, ild_r)
    }
}

fn fractional_delay(buf: &mut [f32; 64], w: &mut usize, x: f32, delay: f32) -> f32 {
    buf[*w] = x;
    let di = delay.floor() as usize;
    let f = delay - di as f32;
    let i0 = (*w + 64 - di) % 64;
    let i1 = (*w + 64 - di - 1) % 64;
    let y = buf[i0] * (1.0 - f) + buf[i1] * f;
    *w = (*w + 1) % 64;
    y
}

