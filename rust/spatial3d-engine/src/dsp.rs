//! Pièce, limiteur à anticipation, alignement de distance.

pub struct RoomReverb {
    line: [Vec<f32>; 8],
    pos: [usize; 8],
    fb: [f32; 8],
    lp: [f32; 8],
    damp: f32,
    pre: Vec<f32>,
    pre_pos: usize,
}

impl RoomReverb {
    pub fn new(fs: f64, rt60: f64, predelay_ms: f64) -> Self {
        let ms = [23.1, 27.7, 31.3, 36.7, 40.9, 45.3, 51.1, 57.7];
        let mut line: [Vec<f32>; 8] = Default::default();
        let mut fb = [0.0f32; 8];
        for i in 0..8 {
            let len = ((ms[i] * 1e-3 * fs) as usize).max(8);
            line[i] = vec![0.0; len];
            fb[i] = 10f64.powf(-3.0 * (ms[i] * 1e-3) / rt60) as f32;
        }
        let pre_len = ((predelay_ms * 1e-3 * fs) as usize).max(1);
        Self {
            line,
            pos: [0; 8],
            fb,
            lp: [0.0; 8],
            damp: 0.3,
            pre: vec![0.0; pre_len],
            pre_pos: 0,
        }
    }

    pub fn process(&mut self, input: &[f32], out_lr: &mut [f32], wet: f32) {
        if wet <= 0.0 || self.pre.is_empty() {
            return;
        }
        let frames = input.len().min(out_lr.len() / 2);
        let norm = 1.0 / (8.0f32).sqrt();
        for n in 0..frames {
            let x = self.pre[self.pre_pos];
            self.pre[self.pre_pos] = input[n];
            self.pre_pos = (self.pre_pos + 1) % self.pre.len();
            let mut o = [0.0f32; 8];
            for i in 0..8 {
                let v = self.line[i][self.pos[i]];
                self.lp[i] += (1.0 - self.damp) * (v - self.lp[i]);
                o[i] = self.lp[i];
            }
            let mut h = o;
            let mut len = 1;
            while len < 8 {
                let mut i = 0;
                while i < 8 {
                    for j in i..i + len {
                        let a = h[j];
                        let b = h[j + len];
                        h[j] = a + b;
                        h[j + len] = a - b;
                    }
                    i += len << 1;
                }
                len <<= 1;
            }
            for i in 0..8 {
                self.line[i][self.pos[i]] = x + self.fb[i] * h[i] * norm;
                self.pos[i] = (self.pos[i] + 1) % self.line[i].len();
            }
            out_lr[2 * n] += wet * 0.5 * (o[0] + o[2] + o[4] + o[6]);
            out_lr[2 * n + 1] += wet * 0.5 * (o[1] + o[3] + o[5] + o[7]);
        }
    }
}

pub struct Limiter {
    ch: usize,
    l: usize,
    thr: f32,
    env: f32,
    rel: f32,
    min_env: f32,
    delay: Vec<f32>,
    dpos: usize,
    minq: Vec<(i64, f32)>,
    min_head: usize,
    avg: Vec<f32>,
    apos: usize,
    avg_sum: f64,
    n: i64,
}

impl Limiter {
    pub fn new(fs: f64, channels: usize, thr: f32, release_ms: f64, lookahead_ms: f64) -> Self {
        let l = ((lookahead_ms * 1e-3 * fs).round() as usize).max(1);
        Self {
            ch: channels.max(1),
            l,
            thr,
            env: 1.0,
            rel: (1.0 - (-1.0 / (release_ms * 1e-3 * fs)).exp()) as f32,
            min_env: 1.0,
            delay: vec![0.0; (l - 1) * channels.max(1)],
            dpos: 0,
            minq: Vec::with_capacity(4096 + l + 16),
            min_head: 0,
            avg: vec![1.0; l],
            apos: 0,
            avg_sum: l as f64,
            n: 0,
        }
    }

    pub fn latency_frames(&self) -> usize {
        self.l.saturating_sub(1)
    }

    pub fn reduction_db(&self) -> f32 {
        20.0 * self.min_env.max(1e-6).log10()
    }

    pub fn process(&mut self, x: &mut [f32], frames: usize) {
        let ch = self.ch;
        for f in 0..frames {
            let base = f * ch;
            if base + ch > x.len() {
                break;
            }
            let mut pk = 0.0f32;
            for c in 0..ch {
                pk = pk.max(x[base + c].abs());
            }
            let req = if pk > self.thr { self.thr / pk } else { 1.0 };
            while self.minq.len() > self.min_head && self.minq.last().map(|p| p.1).unwrap_or(0.0) >= req {
                self.minq.pop();
            }
            self.minq.push((self.n, req));
            while self.min_head < self.minq.len() && self.minq[self.min_head].0 <= self.n - self.l as i64 {
                self.min_head += 1;
            }
            if self.min_head > 4096 {
                self.minq.drain(0..self.min_head);
                self.min_head = 0;
            }
            let m = self.minq[self.min_head].1;
            self.avg_sum += m as f64 - self.avg[self.apos] as f64;
            self.avg[self.apos] = m;
            self.apos = (self.apos + 1) % self.avg.len();
            let s = (self.avg_sum / self.l as f64).min(1.0) as f32;
            if s < self.env {
                self.env = s;
            } else {
                self.env += (s - self.env) * self.rel;
            }
            self.min_env = self.min_env.min(self.env);
            if self.l > 1 {
                let d = self.dpos * ch;
                for c in 0..ch {
                    let incoming = x[base + c];
                    x[base + c] = self.delay[d + c] * self.env;
                    self.delay[d + c] = incoming;
                }
                self.dpos = (self.dpos + 1) % (self.l - 1);
            } else {
                for c in 0..ch {
                    x[base + c] *= self.env;
                }
            }
            self.n += 1;
        }
    }
}

#[derive(Clone, Copy)]
struct Tap {
    delay: i32,
    gain: f32,
}

pub struct DistanceAligner {
    ch: usize,
    mask: usize,
    w: usize,
    xf_len: usize,
    max_delay: i32,
    fs: f64,
    buf: Vec<f32>,
    cur: Vec<Tap>,
    next: Vec<Tap>,
    xf: i32,
    pending: Option<Vec<Tap>>,
}

impl DistanceAligner {
    pub fn new(channels: usize, fs: f64, max_delay_sec: f64) -> Self {
        let ch = channels.min(32).max(1);
        let max_delay = (max_delay_sec * fs).ceil() as i32;
        let xf_len = ((0.010 * fs).round() as usize).max(1);
        let mut n = 1usize;
        while n < (max_delay as usize + 16384 + 2) {
            n <<= 1;
        }
        Self {
            ch,
            mask: n - 1,
            w: 0,
            xf_len,
            max_delay,
            fs,
            buf: vec![0.0; n * ch],
            cur: vec![Tap { delay: 0, gain: 1.0 }; ch],
            next: vec![Tap { delay: 0, gain: 1.0 }; ch],
            xf: -1,
            pending: None,
        }
    }

    pub fn set_targets(&mut self, delay_sec: &[f64], gain: &[f64]) {
        let mut taps = vec![Tap { delay: 0, gain: 1.0 }; self.ch];
        for c in 0..self.ch {
            let d = delay_sec.get(c).copied().unwrap_or(0.0);
            taps[c].delay = ((d * self.fs).round() as i32).clamp(0, self.max_delay);
            taps[c].gain = gain.get(c).copied().unwrap_or(1.0) as f32;
        }
        self.pending = Some(taps);
    }

    pub fn process(&mut self, io: &mut [f32], frames: usize) {
        if let Some(taps) = self.pending.take() {
            if self.xf < 0 {
                let diff = taps.iter().zip(self.cur.iter()).any(|(a, b)| a.delay != b.delay || a.gain != b.gain);
                self.next = taps;
                if diff {
                    self.xf = 0;
                }
            } else {
                self.pending = Some(taps);
            }
        }
        let ch = self.ch;
        let any = self.xf >= 0 || self.cur.iter().any(|t| t.delay != 0 || (t.gain - 1.0).abs() > 1e-8);
        for f in 0..frames {
            let row = ((self.w + f) & self.mask) * ch;
            for c in 0..ch {
                self.buf[row + c] = io[f * ch + c];
            }
        }
        if any {
            for f in 0..frames {
                let pos = (self.w + f) as i32;
                let t = if self.xf >= 0 {
                    (self.xf + 1) as f32 / self.xf_len as f32
                } else {
                    0.0
                };
                for c in 0..ch {
                    let a_i = ((pos - self.cur[c].delay) as usize & self.mask) * ch + c;
                    let a = self.buf[a_i] * self.cur[c].gain;
                    let mut y = a;
                    if self.xf >= 0 {
                        let b_i = ((pos - self.next[c].delay) as usize & self.mask) * ch + c;
                        let b = self.buf[b_i] * self.next[c].gain;
                        y = a + t * (b - a);
                    }
                    io[f * ch + c] = y;
                }
                if self.xf >= 0 {
                    self.xf += 1;
                    if self.xf >= self.xf_len as i32 {
                        self.cur.clone_from(&self.next);
                        self.xf = -1;
                    }
                }
            }
        }
        self.w = (self.w + frames) & self.mask;
    }
}

pub fn distance_alignment(dists: &[f64], headphones: bool) -> (Vec<f64>, Vec<f64>) {
    let n = dists.len();
    let mut delay = vec![0.0; n];
    let mut gain = vec![1.0; n];
    if headphones || n == 0 {
        return (delay, gain);
    }
    let dmax = dists.iter().copied().fold(0.0, f64::max);
    if dmax <= 0.0 {
        return (delay, gain);
    }
    for i in 0..n {
        delay[i] = (dmax - dists[i]) / 343.0;
        gain[i] = dists[i] / dmax;
    }
    (delay, gain)
}
