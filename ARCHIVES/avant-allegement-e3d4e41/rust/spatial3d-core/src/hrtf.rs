//! HRTF MIT KEMAR intégrée (710 directions, 512 points, 48 kHz).
//! Interpolation barycentrique sur le triangle de mesures, ITD recalé.

use crate::math::{dir_vec, Vec3};

static KEMAR: &[u8] = include_bytes!("../../../res/hrtf_kemar_48k.bin");

#[derive(Clone, Debug)]
pub struct Hrir {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

#[derive(Clone)]
pub struct HrtfTable {
    pub count: usize,
    pub taps: usize,
    pub fs: f32,
    dir: Vec<Vec3>,
    /// [dir][ear 0=L 1=R][tap]
    ir: Vec<f32>,
}

impl HrtfTable {
    pub fn kemar() -> Result<Self, &'static str> {
        Self::from_bytes(KEMAR)
    }

    pub fn from_bytes(b: &[u8]) -> Result<Self, &'static str> {
        if b.len() < 24 || &b[0..4] != b"S3DH" {
            return Err("HRTF: en-tête S3DH absent");
        }
        let ver = rd32(b, 4);
        if ver != 1 {
            return Err("HRTF: version inconnue");
        }
        let count = rd32(b, 8) as usize;
        let taps = rd32(b, 12) as usize;
        let fs = rd32(b, 16) as f32;
        let scale = f32::from_bits(rd32(b, 20));
        let stride = 4 + 4 * taps;
        if 24 + count * stride > b.len() {
            return Err("HRTF: fichier tronqué");
        }
        let mut dir = vec![Vec3::default(); count];
        let mut ir = vec![0.0f32; count * 2 * taps];
        for m in 0..count {
            let q = 24 + m * stride;
            let az = rd16(b, q) as f32 / 10.0;
            let el = rd16(b, q + 2) as f32 / 10.0;
            dir[m] = dir_vec(az, el);
            for ear in 0..2 {
                for n in 0..taps {
                    let o = q + 4 + (ear * taps + n) * 2;
                    ir[(m * 2 + ear) * taps + n] = rd16(b, o) as f32 * scale;
                }
            }
        }
        Ok(Self {
            count,
            taps,
            fs,
            dir,
            ir,
        })
    }

    fn tap(&self, m: usize, ear: usize, n: usize) -> f32 {
        self.ir[(m * 2 + ear) * self.taps + n]
    }

    /// Table déjà convertie en f32, éventuellement rééchantillonnée. Hors chemin audio.
    pub fn resampled(mut self, fs: f32) -> Self {
        if (fs - self.fs).abs() < 0.5 {
            return self;
        }
        let mut ir = Vec::with_capacity(self.count * 2);
        let mut taps = 0usize;
        let mut planes: Vec<Vec<f32>> = Vec::with_capacity(self.count * 2);
        for m in 0..self.count {
            for ear in 0..2 {
                let src = &self.ir[(m * 2 + ear) * self.taps..(m * 2 + ear + 1) * self.taps];
                let y = resample_ir(src, self.fs, fs);
                taps = taps.max(y.len());
                planes.push(y);
            }
        }
        ir.resize(self.count * 2 * taps, 0.0);
        for (i, p) in planes.iter().enumerate() {
            ir[i * taps..i * taps + p.len()].copy_from_slice(p);
        }
        self.taps = taps;
        self.fs = fs;
        self.ir = ir;
        self
    }

    /// Écrit la réponse interpolée dans des tampons déjà alloués. `left.len()` et `right.len()`
    /// doivent être >= `self.taps`. Aucune allocation.
    pub fn hrir_into(&self, az: f32, el: f32, left: &mut [f32], right: &mut [f32]) {
        let t = self.taps;
        left[..t].fill(0.0);
        right[..t].fill(0.0);
        if left.len() > t {
            left[t..].fill(0.0);
        }
        if right.len() > t {
            right[t..].fill(0.0);
        }
        let v = dir_vec(az, el);
        const K: usize = 12;
        let mut idx = [0usize; K];
        let mut dt = [-2.0f32; K];
        for m in 0..self.count {
            let d = v.dot(self.dir[m]);
            for k in 0..K {
                if d > dt[k] {
                    for q in (k + 1..K).rev() {
                        dt[q] = dt[q - 1];
                        idx[q] = idx[q - 1];
                    }
                    dt[k] = d;
                    idx[k] = m;
                    break;
                }
            }
        }
        let mut sel = [idx[0], idx[0], idx[0]];
        let mut w = [1.0f32, 0.0, 0.0];
        if dt[0].clamp(-1.0, 1.0).acos() > 1e-3 {
            let mut best = 1e9f32;
            let mut found = false;
            for a in 0..K {
                for b in (a + 1)..K {
                    for c in (b + 1)..K {
                        let a3 = self.dir[idx[a]];
                        let b3 = self.dir[idx[b]];
                        let c3 = self.dir[idx[c]];
                        let det = a3.dot(b3.cross(c3));
                        if det.abs() < 1e-9 {
                            continue;
                        }
                        let g1 = v.dot(b3.cross(c3)) / det;
                        let g2 = a3.dot(v.cross(c3)) / det;
                        let g3 = a3.dot(b3.cross(v)) / det;
                        if g1 < -1e-9 || g2 < -1e-9 || g3 < -1e-9 {
                            continue;
                        }
                        let size = 3.0 - a3.dot(b3) - b3.dot(c3) - a3.dot(c3);
                        if size >= best {
                            continue;
                        }
                        best = size;
                        found = true;
                        let gs = g1 + g2 + g3;
                        sel = [idx[a], idx[b], idx[c]];
                        w = [g1 / gs, g2 / gs, g3 / gs];
                    }
                }
            }
            if !found {
                let mut ws = 0.0;
                for k in 0..3 {
                    sel[k] = idx[k];
                    w[k] = 1.0 / dt[k].clamp(-1.0, 1.0).acos().max(1e-6);
                    ws += w[k];
                }
                for x in &mut w {
                    *x /= ws;
                }
            }
        }
        for ear in 0..2 {
            let mut on = [0.0f32; 3];
            let mut target = 0.0;
            for k in 0..3 {
                if w[k] > 1e-9 {
                    on[k] = self.onset(sel[k], ear);
                    target += w[k] * on[k];
                }
            }
            let acc = if ear == 0 { &mut left[..t] } else { &mut right[..t] };
            for k in 0..3 {
                if w[k] > 1e-9 {
                    self.add_shifted(sel[k], ear, target - on[k], w[k], acc);
                }
            }
        }
    }

    /// Réponse interpolée à la fréquence de la table. Alloue : hors temps réel.
    pub fn hrir(&self, az: f32, el: f32, fs: f32) -> Hrir {
        let table = if (fs - self.fs).abs() >= 0.5 {
            self.clone().resampled(fs)
        } else {
            self.clone()
        };
        let mut left = vec![0.0f32; table.taps];
        let mut right = vec![0.0f32; table.taps];
        table.hrir_into(az, el, &mut left, &mut right);
        Hrir { left, right }
    }

    fn onset(&self, m: usize, ear: usize) -> f32 {
        let mut pk = 0.0f32;
        for n in 0..self.taps {
            pk = pk.max(self.tap(m, ear, n).abs());
        }
        let thr = 0.1 * pk;
        for n in 0..self.taps {
            let b = self.tap(m, ear, n).abs();
            if b < thr {
                continue;
            }
            if n == 0 {
                return 0.0;
            }
            let a = self.tap(m, ear, n - 1).abs();
            return if b > a {
                (n - 1) as f32 + (thr - a) / (b - a)
            } else {
                n as f32
            };
        }
        0.0
    }

    fn add_shifted(&self, m: usize, ear: usize, shift: f32, w: f32, acc: &mut [f32]) {
        let t = self.taps;
        let ri = shift.round();
        if (shift - ri).abs() < 1e-4 {
            let s = ri as i32;
            for n in 0..t {
                let src = n as i32 - s;
                if src >= 0 && (src as usize) < t {
                    acc[n] += w * self.tap(m, ear, src as usize);
                }
            }
            return;
        }
        const H: i32 = 16;
        const BETA: f32 = 8.0;
        let i0b = bessel_i0(BETA);
        let si = shift.floor() as i32;
        let fr = shift - si as f32;
        let mut h = [0.0f32; 32];
        for k in 0..32 {
            let d = (k as i32 - (H - 1)) as f32 - fr;
            let sinc = if d.abs() < 1e-9 {
                1.0
            } else {
                (std::f32::consts::PI * d).sin() / (std::f32::consts::PI * d)
            };
            let r = d / H as f32;
            h[k] = if r.abs() >= 1.0 {
                0.0
            } else {
                sinc * bessel_i0(BETA * (1.0 - r * r).sqrt()) / i0b
            };
        }
        for n in 0..t {
            let mut y = 0.0;
            for k in 0..32 {
                let src = n as i32 - si - (k as i32 - (H - 1));
                if src >= 0 && (src as usize) < t {
                    y += h[k] * self.tap(m, ear, src as usize);
                }
            }
            acc[n] += w * y;
        }
    }
}

fn rd32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn rd16(b: &[u8], o: usize) -> i16 {
    i16::from_le_bytes([b[o], b[o + 1]])
}

fn bessel_i0(x: f32) -> f32 {
    let mut sum = 1.0f32;
    let mut term = 1.0f32;
    for k in 1..40 {
        let t = x / (2.0 * k as f32);
        term *= t * t;
        sum += term;
        if term < 1e-12 * sum {
            break;
        }
    }
    sum
}

pub fn resample_ir(x: &[f32], from_hz: f32, to_hz: f32) -> Vec<f32> {
    if (from_hz - to_hz).abs() < 0.5 || x.is_empty() {
        return x.to_vec();
    }
    let r = to_hz / from_hz;
    let n = (x.len() as f32 * r).ceil() as usize;
    let cut = r.min(1.0);
    let half = 24i32;
    let mut y = vec![0.0f32; n];
    for i in 0..n {
        let t = i as f32 / r;
        let c = t.floor() as i32;
        let mut acc = 0.0f32;
        for k in (c - half + 1)..=(c + half) {
            if k < 0 || k as usize >= x.len() {
                continue;
            }
            let d = t - k as f32;
            let a = d * cut;
            let s = if a.abs() < 1e-9 {
                1.0
            } else {
                (std::f32::consts::PI * a).sin() / (std::f32::consts::PI * a)
            };
            let w = if d.abs() >= half as f32 {
                0.0
            } else {
                0.5 * (1.0 + (std::f32::consts::PI * d / half as f32).cos())
            };
            acc += x[k as usize] * s * w * cut;
        }
        y[i] = acc / r;
    }
    y
}

/// ITD en microsecondes par intercorrélation sous ~1,5 kHz.
pub fn itd_us(left: &[f32], right: &[f32], fs: f32) -> f32 {
    let lp = |x: &[f32]| {
        let a = (-2.0 * std::f32::consts::PI * 1500.0 / fs).exp();
        let mut y = vec![0.0f32; x.len()];
        let mut s1 = 0.0;
        let mut s2 = 0.0;
        for i in 0..x.len() {
            s1 = (1.0 - a) * x[i] + a * s1;
            s2 = (1.0 - a) * s1 + a * s2;
            y[i] = s2;
        }
        y
    };
    let l = lp(left);
    let r = lp(right);
    let mut best = 0i32;
    let mut best_c = f32::NEG_INFINITY;
    let mut corr = [0.0f32; 81];
    for k in -40..=40 {
        let mut s = 0.0;
        for n in 0..l.len() {
            let m = n as i32 + k;
            if m >= 0 && (m as usize) < r.len() {
                s += l[n] * r[m as usize];
            }
        }
        corr[(k + 40) as usize] = s;
        if s > best_c {
            best_c = s;
            best = k;
        }
    }
    let mut fr = 0.0;
    if best > -40 && best < 40 {
        let a = corr[(best + 39) as usize];
        let b = corr[(best + 40) as usize];
        let d = corr[(best + 41) as usize];
        let den = a - 2.0 * b + d;
        if den.abs() > 1e-12 {
            fr = 0.5 * (a - d) / den;
        }
    }
    (best as f32 + fr) / fs * 1e6
}
