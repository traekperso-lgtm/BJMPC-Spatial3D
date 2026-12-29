//! Rééchantillonnage de dérive et étage d’entrée du temps réel.

const HALF: usize = 24;
const PHASES: usize = 256;

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut t = 1.0;
    for k in 1..40 {
        t *= (x / (2.0 * k as f64)) * (x / (2.0 * k as f64));
        sum += t;
        if t < 1e-12 * sum {
            break;
        }
    }
    sum
}

pub struct AdaptiveResampler {
    ch: usize,
    buf: Vec<f32>,
    start: usize,
    pos: f64,
    tab: Vec<f32>,
}

impl AdaptiveResampler {
    pub const HALF: usize = HALF;

    pub fn new(channels: usize) -> Self {
        let mut r = Self {
            ch: channels.max(1),
            buf: Vec::new(),
            start: 0,
            pos: (HALF - 1) as f64,
            tab: Vec::new(),
        };
        r.build_table(0.915);
        r.reset();
        r
    }

    fn build_table(&mut self, cutoff: f64) {
        let n = 2 * HALF;
        let beta = 7.0;
        let i0b = bessel_i0(beta);
        self.tab = vec![0.0; (PHASES + 1) * n];
        for p in 0..=PHASES {
            let mu = p as f64 / PHASES as f64;
            let mut sum = 0.0;
            let row = p * n;
            for k in 0..n {
                let d = (k as f64 - (HALF as f64 - 1.0)) - mu;
                let x = d * cutoff;
                let sinc = if x.abs() < 1e-12 {
                    1.0
                } else {
                    (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
                };
                let r = d / HALF as f64;
                let w = if r.abs() >= 1.0 {
                    0.0
                } else {
                    bessel_i0(beta * (1.0 - r * r).sqrt()) / i0b
                };
                self.tab[row + k] = (cutoff * sinc * w) as f32;
                sum += self.tab[row + k] as f64;
            }
            for k in 0..n {
                self.tab[row + k] = (self.tab[row + k] as f64 / sum) as f32;
            }
        }
    }

    pub fn set_nominal_ratio(&mut self, ratio: f64) {
        self.build_table(0.915 * (1.0 / ratio.max(1e-3)).min(1.0));
    }

    pub fn reset(&mut self) {
        self.start = 0;
        self.buf = vec![0.0; (HALF - 1) * self.ch];
        self.pos = (HALF - 1) as f64;
    }

    pub fn push(&mut self, interleaved: &[f32]) {
        if interleaved.is_empty() {
            return;
        }
        if self.start > 0 && self.buf.len() + interleaved.len() > self.buf.capacity() {
            self.buf.drain(0..self.start);
            self.start = 0;
        }
        self.buf.extend_from_slice(interleaved);
    }

    pub fn available(&self) -> f64 {
        let frames = ((self.buf.len() - self.start) / self.ch) as f64;
        (frames - HALF as f64 - self.pos).max(0.0)
    }

    pub fn pull(&mut self, out: &mut [f32], frames: usize, ratio: f64) -> usize {
        let n_in = (self.buf.len() - self.start) / self.ch;
        let n_taps = 2 * HALF;
        let mut n = 0usize;
        while n < frames {
            let i = self.pos as usize;
            if i + HALF >= n_in {
                break;
            }
            let fp = (self.pos - i as f64) * PHASES as f64;
            let p = (fp as usize).min(PHASES - 1);
            let t = (fp - p as f64) as f32;
            let r0 = p * n_taps;
            let r1 = r0 + n_taps;
            let x0 = self.start + (i - (HALF - 1)) * self.ch;
            for c in 0..self.ch {
                let mut acc = 0.0f32;
                for k in 0..n_taps {
                    let g = self.tab[r0 + k] + t * (self.tab[r1 + k] - self.tab[r0 + k]);
                    acc += g * self.buf[x0 + k * self.ch + c];
                }
                out[n * self.ch + c] = acc;
            }
            self.pos += ratio;
            n += 1;
        }
        let ip = self.pos as usize;
        let keep_from = ip.saturating_sub(HALF - 1);
        if keep_from > 0 {
            let drop = keep_from.min(n_in);
            self.start += drop * self.ch;
            self.pos -= drop as f64;
        }
        n
    }

    pub fn drop_oldest(&mut self, keep: f64) {
        let avail = self.available();
        if avail <= keep {
            return;
        }
        let drop = (avail - keep) as usize;
        let n_in = (self.buf.len() - self.start) / self.ch;
        self.start += drop.min(n_in) * self.ch;
        if self.buf.len() - self.start < (HALF - 1) * self.ch {
            self.reset();
        }
    }
}

pub struct DriftController {
    nominal: f64,
    in_rate: f64,
    out_rate: f64,
    margin: f64,
    max_margin: f64,
    min_margin: f64,
    quiet: f64,
    since_underrun: f64,
    bad_margin: f64,
    win_low: f64,
    win_time: f64,
    last_low: f64,
    integ: f64,
    adj: f64,
}

impl DriftController {
    pub const FLOOR_MS: f64 = 12.0;

    pub fn new(in_rate: f64, out_rate: f64, margin_ms: f64, max_margin_ms: f64) -> Self {
        let margin_ms = margin_ms.max(Self::FLOOR_MS);
        Self {
            nominal: in_rate / out_rate,
            in_rate,
            out_rate,
            margin: margin_ms * 1e-3 * in_rate,
            max_margin: max_margin_ms.max(Self::FLOOR_MS) * 1e-3 * in_rate,
            min_margin: Self::FLOOR_MS * 1e-3 * in_rate,
            quiet: 0.0,
            since_underrun: 1e9,
            bad_margin: 0.0,
            win_low: 1e18,
            win_time: 0.0,
            last_low: margin_ms * 1e-3 * in_rate,
            integ: 0.0,
            adj: 0.0,
        }
    }

    pub fn ratio(&self) -> f64 {
        self.nominal * (1.0 + self.adj)
    }
    pub fn ppm(&self) -> f64 {
        self.adj * 1e6
    }
    pub fn drift_ppm(&self) -> f64 {
        self.integ * 1e6
    }
    pub fn margin_frames(&self) -> f64 {
        self.margin
    }
    pub fn prime_frames(&self) -> f64 {
        self.margin * 2.0
    }
    pub fn margin_ms(&self) -> f64 {
        self.margin / self.in_rate * 1000.0
    }
    pub fn low_ms(&self) -> f64 {
        self.last_low / self.in_rate * 1000.0
    }

    pub fn on_underrun(&mut self) {
        self.bad_margin = self.bad_margin.max(self.margin);
        self.margin = (self.margin + 0.003 * self.in_rate).min(self.max_margin);
        self.win_low = 1e18;
        self.win_time = 0.0;
        self.quiet = 0.0;
        self.since_underrun = 0.0;
    }

    pub fn update(&mut self, residual: f64, out_frames: usize) -> f64 {
        self.win_low = self.win_low.min(residual);
        self.win_time += out_frames as f64 / self.out_rate;
        self.quiet += out_frames as f64 / self.out_rate;
        self.since_underrun += out_frames as f64 / self.out_rate;
        if self.since_underrun > 1800.0 {
            self.bad_margin = 0.0;
        }
        if self.quiet >= 60.0 && self.margin > self.min_margin {
            let next = (self.margin - 0.001 * self.in_rate).max(self.min_margin);
            if next > self.bad_margin + 0.5e-3 * self.in_rate {
                self.margin = next;
            }
            self.quiet = 0.0;
        }
        if self.win_time >= 0.5 {
            self.last_low = self.win_low;
            let err = (self.win_low - self.margin) / self.in_rate;
            self.integ = (self.integ + 0.02 * err * self.win_time).clamp(-0.0015, 0.0015);
            self.adj = (0.1 * err + self.integ).clamp(-0.002, 0.002);
            self.win_low = 1e18;
            self.win_time = 0.0;
        }
        self.nominal * (1.0 + self.adj)
    }
}

pub struct LiveInputStage {
    ch: usize,
    fade: usize,
    in_rate: f64,
    rs: AdaptiveResampler,
    dc: DriftController,
    priming: bool,
    fade_in: i32,
    underruns: i32,
    drops: i32,
    old: Vec<f32>,
}

impl LiveInputStage {
    pub fn new(channels: usize, in_rate: f64, out_rate: f64, margin_ms: i32) -> Self {
        let mut rs = AdaptiveResampler::new(channels);
        rs.set_nominal_ratio(in_rate / out_rate);
        Self {
            ch: channels,
            fade: ((0.002 * out_rate).round() as usize).max(16),
            in_rate,
            rs,
            dc: DriftController::new(in_rate, out_rate, margin_ms as f64, 200.0),
            priming: true,
            fade_in: 0,
            underruns: 0,
            drops: 0,
            old: Vec::new(),
        }
    }

    pub fn feed(&mut self, interleaved: &[f32]) {
        self.rs.push(interleaved);
    }
    pub fn controller(&self) -> &DriftController {
        &self.dc
    }
    pub fn underruns(&self) -> i32 {
        self.underruns
    }
    pub fn drops(&self) -> i32 {
        self.drops
    }

    pub fn produce(&mut self, out: &mut [f32], frames: usize, source_idle: bool) {
        out[..frames * self.ch].fill(0.0);
        if self.priming {
            if self.rs.available() < self.dc.prime_frames() {
                return;
            }
            self.priming = false;
            self.fade_in = self.fade as i32;
        }
        let ratio = self.dc.ratio();
        let mut xf = 0usize;
        if self.rs.available() > self.dc.margin_frames() + 0.25 * self.in_rate {
            self.old = vec![0.0; self.fade * self.ch];
            xf = self.rs.pull(&mut self.old, self.fade, ratio);
            self.rs.drop_oldest(self.dc.prime_frames());
            self.drops += 1;
        }
        let mut n = frames;
        let mut under = false;
        if self.rs.available() < (frames + self.fade) as f64 * ratio + 3.0 {
            under = true;
            n = frames.min((((self.rs.available() - 3.0) / ratio).max(0.0)) as usize);
        }
        let got = self.rs.pull(out, n, ratio);
        if xf > 0 {
            let k = xf.min(got);
            for i in 0..k {
                let t = (i + 1) as f32 / (k + 1) as f32;
                for c in 0..self.ch {
                    let idx = i * self.ch + c;
                    out[idx] = self.old[idx] * (1.0 - t) + out[idx] * t;
                }
            }
        }
        if self.fade_in > 0 {
            for i in 0..got {
                if self.fade_in <= 0 {
                    break;
                }
                let g = (self.fade as i32 - self.fade_in + 1) as f32 / (self.fade + 1) as f32;
                for c in 0..self.ch {
                    out[i * self.ch + c] *= g;
                }
                self.fade_in -= 1;
            }
        }
        if under {
            let k = got.min(self.fade);
            for i in 0..k {
                let g = (k - i) as f32 / (k + 1) as f32;
                for c in 0..self.ch {
                    out[(got - k + i) * self.ch + c] *= g;
                }
            }
            if !source_idle {
                self.underruns += 1;
                self.dc.on_underrun();
            }
            self.rs.reset();
            self.priming = true;
            self.fade_in = 0;
        } else {
            self.dc.update(self.rs.available(), frames);
        }
    }
}
