//! Session temps réel : capture, compensation, rendu, lecture.

use crate::dsp::distance_alignment;
#[cfg(windows)]
use crate::dsp::{DistanceAligner, Limiter};
use crate::render::{RenderOptions, Renderer, Source};
#[cfg(windows)]
use crate::resample::LiveInputStage;
use spatial3d_core::layout::Layout;
use spatial3d_core::ring::SpscRing;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

pub struct LiveConfig {
    pub output_id: String,
    pub sample_rate: i32,
    pub layout: Layout,
    pub sources: Vec<Source>,
    pub room: f32,
    pub rotate: bool,
    pub gain: f32,
    pub margin_ms: i32,
    pub exclusive: bool,
    pub low_latency: bool,
    pub follow_volume: bool,
    pub journal: String,
}

#[derive(Clone, Default)]
pub struct LiveStatus {
    pub running: bool,
    pub idle: bool,
    pub margin_ms: f64,
    pub low_ms: f64,
    pub drift_ppm: f64,
    pub underruns: i32,
    pub drops: i32,
    pub capture_glitches: i32,
    pub error: String,
    pub warning: String,
    pub output_mode: String,
    pub capture_mode: String,
    pub capture_period_ms: f64,
    pub processing_ms: f64,
    pub output_buffer_ms: f64,
    pub total_latency_ms: f64,
    pub follow_volume: bool,
    pub windows_muted: bool,
    pub windows_volume_db: f64,
    pub windows_volume_pct: f64,
    pub volume_digital: bool,
    pub plan: String,
}

#[cfg(windows)]
fn cap_shared_channels(shared: &Shared) -> usize {
    shared.cap_ch
}

struct Shared {
    cap_ch: usize,
    stop: AtomicBool,
    cap_stop: AtomicBool,
    idle: AtomicBool,
    running: AtomicBool,
    gain_bits: AtomicU32,
    underruns: AtomicI32,
    drops: AtomicI32,
    glitches: AtomicI32,
    last_data_ms: AtomicI32,
    margin_bits: AtomicU64,
    low_bits: AtomicU64,
    drift_bits: AtomicU64,
    out_buf_bits: AtomicU64,
    meters_in: [AtomicU32; 32],
    meters_out: [AtomicU32; 32],
    ring: SpscRing,
    info: Mutex<LiveStatus>,
    started: Instant,
}

impl Shared {
    fn now_ms(&self) -> i32 {
        self.started.elapsed().as_millis() as i32
    }
}

pub struct LiveSession {
    shared: Option<Arc<Shared>>,
    threads: Vec<JoinHandle<()>>,
    renderer_swap: Arc<Mutex<Option<Renderer>>>,
    align_swap: Arc<Mutex<Option<(Vec<f64>, Vec<f64>)>>>,
    in_ch: usize,
    out_rate: i32,
    opt: RenderOptions,
    #[cfg(windows)]
    hush: Option<Arc<Mutex<spatial3d_wasapi::Hush>>>,
    #[cfg(windows)]
    volume: Option<Arc<Mutex<spatial3d_wasapi::VolumeWatch>>>,
}

impl LiveSession {
    pub fn new() -> Self {
        Self {
            shared: None,
            threads: Vec::new(),
            renderer_swap: Arc::new(Mutex::new(None)),
            align_swap: Arc::new(Mutex::new(None)),
            in_ch: 2,
            out_rate: 48000,
            opt: RenderOptions::default(),
            #[cfg(windows)]
            hush: None,
            #[cfg(windows)]
            volume: None,
        }
    }

    pub fn set_gain(&self, gain: f32) {
        if let Some(s) = &self.shared {
            s.gain_bits.store(gain.to_bits(), Ordering::Relaxed);
        }
    }

    pub fn meters(&self, input: &mut [f32], output: &mut [f32]) {
        let Some(s) = &self.shared else { return };
        for i in 0..input.len().min(32) {
            input[i] = f32::from_bits(s.meters_in[i].swap(0, Ordering::Relaxed));
        }
        for i in 0..output.len().min(32) {
            output[i] = f32::from_bits(s.meters_out[i].swap(0, Ordering::Relaxed));
        }
    }

    pub fn status(&self) -> LiveStatus {
        let Some(s) = &self.shared else {
            return LiveStatus::default();
        };
        let mut st = s.info.lock().unwrap().clone();
        st.running = s.running.load(Ordering::Relaxed);
        st.idle = s.idle.load(Ordering::Relaxed);
        st.margin_ms = f64::from_bits(s.margin_bits.load(Ordering::Relaxed));
        st.low_ms = f64::from_bits(s.low_bits.load(Ordering::Relaxed));
        st.drift_ppm = f64::from_bits(s.drift_bits.load(Ordering::Relaxed));
        st.underruns = s.underruns.load(Ordering::Relaxed);
        st.drops = s.drops.load(Ordering::Relaxed);
        st.capture_glitches = s.glitches.load(Ordering::Relaxed);
        st.output_buffer_ms = f64::from_bits(s.out_buf_bits.load(Ordering::Relaxed));
        if st.output_buffer_ms > 0.0 {
            st.total_latency_ms =
                st.capture_period_ms + st.margin_ms + st.processing_ms + st.output_buffer_ms;
        }
        #[cfg(windows)]
        if let Some(v) = &self.volume {
            let v = v.lock().unwrap();
            st.follow_volume = true;
            st.windows_muted = v.muted();
            st.windows_volume_db = v.level_db() as f64;
            st.windows_volume_pct = v.level_percent() as f64;
            st.volume_digital = v.digital();
        }
        st
    }

    pub fn replace_renderer(&mut self, layout: Layout, sources: Vec<Source>) -> Result<(), String> {
        let renderer = Renderer::new(
            sources,
            self.in_ch,
            layout.clone(),
            self.out_rate as f32,
            self.opt.clone(),
        )?;
        let dists: Vec<f64> = layout.speakers.iter().map(|s| s.dist as f64).collect();
        let aligned = distance_alignment(&dists, layout.headphones);
        *self.renderer_swap.lock().unwrap() = Some(renderer);
        *self.align_swap.lock().unwrap() = Some(aligned);
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(s) = &self.shared {
            s.stop.store(true, Ordering::Relaxed);
            s.cap_stop.store(true, Ordering::Relaxed);
        }
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        #[cfg(windows)]
        {
            if let Some(v) = self.volume.take() {
                v.lock().unwrap().stop();
            }
            if let Some(h) = self.hush.take() {
                h.lock().unwrap().stop();
            }
        }
        if let Some(s) = &self.shared {
            s.running.store(false, Ordering::Relaxed);
        }
        self.shared = None;
    }
}

impl Drop for LiveSession {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(windows)]
fn feed_meters(slots: &[AtomicU32; 32], x: &[f32], frames: usize, ch: usize) {
    let n = ch.min(32);
    let mut pk = [0.0f32; 32];
    for f in 0..frames {
        for c in 0..n {
            if f * ch + c < x.len() {
                pk[c] = pk[c].max(x[f * ch + c].abs());
            }
        }
    }
    for c in 0..n {
        let mut cur = f32::from_bits(slots[c].load(Ordering::Relaxed));
        while pk[c] > cur {
            match slots[c].compare_exchange_weak(
                cur.to_bits(),
                pk[c].to_bits(),
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(v) => cur = f32::from_bits(v),
            }
        }
    }
}

#[cfg(not(windows))]
impl LiveSession {
    pub fn start(&mut self, _cfg: LiveConfig) -> Result<(), String> {
        Err("le temps réel Windows n’existe pas sur cette machine".into())
    }
}

#[cfg(windows)]
impl LiveSession {
    pub fn start(&mut self, cfg: LiveConfig) -> Result<(), String> {
        self.stop();
        if !spatial3d_wasapi::process_loopback_available() {
            return Err("Le son 3D en direct demande Windows 10 version 2004 ou plus recent.".into());
        }
        spatial3d_wasapi::restore_hushed(&cfg.journal);
        release_leftover_cable(&cfg.output_id);

        let rate = if cfg.sample_rate > 0 { cfg.sample_rate } else { 48000 };
        // IAudioClient n’est pas Send : la capture s’ouvre sur son propre fil.
        let (info_tx, info_rx) = std::sync::mpsc::sync_channel(1);
        let (run_tx, run_rx) = std::sync::mpsc::sync_channel::<(
            Arc<Shared>,
            Arc<Mutex<spatial3d_wasapi::Hush>>,
        )>(1);
        let cap_thread = std::thread::spawn(move || {
            let mut loopback = match spatial3d_wasapi::Loopback::open(rate) {
                Ok(lb) => lb,
                Err(e) => {
                    let _ = info_tx.send(Err(e));
                    return;
                }
            };
            let info = (
                loopback.channels,
                loopback.rate,
                loopback.period_ms,
                loopback.mode.clone(),
            );
            if info_tx.send(Ok(info)).is_err() {
                return;
            }
            let Ok((cap_shared, cap_hush)) = run_rx.recv() else {
                return;
            };
            let cap_ch = cap_shared_channels(&cap_shared);
            let mut scratch = Vec::new();
            let result = loopback.run(
                |data, _silent, discontinuity| {
                    if discontinuity {
                        cap_shared.glitches.fetch_add(1, Ordering::Relaxed);
                    }
                    let mut peak = 0.0f32;
                    for &s in data {
                        peak = peak.max(s.abs());
                    }
                    let gain = {
                        let h = cap_hush.lock().unwrap();
                        h.note_raw_peak(peak);
                        h.gain()
                    };
                    let samples = if (gain - 1.0).abs() > 1e-6 {
                        scratch.resize(data.len(), 0.0);
                        for (d, s) in scratch.iter_mut().zip(data.iter()) {
                            *d = *s * gain;
                        }
                        scratch.as_slice()
                    } else {
                        data
                    };
                    if cap_shared.ring.push(samples, cap_ch) < samples.len() {
                        cap_shared.drops.fetch_add(1, Ordering::Relaxed);
                    }
                    cap_shared
                        .last_data_ms
                        .store(cap_shared.now_ms(), Ordering::Relaxed);
                },
                || cap_shared.cap_stop.load(Ordering::Relaxed),
            );
            if let Err(e) = result {
                cap_shared.info.lock().unwrap().error = e;
                cap_shared.stop.store(true, Ordering::Relaxed);
            }
        });
        let (cap_channels, cap_rate_raw, cap_period, capture_label) = match info_rx.recv() {
            Ok(Ok(info)) => info,
            Ok(Err(e)) => {
                let _ = cap_thread.join();
                return Err(e);
            }
            Err(_) => return Err("ouverture de la capture interrompue".into()),
        };
        let cap_ch = cap_channels.max(1) as usize;
        let cap_rate = cap_rate_raw.max(1);
        let capture_mode = format!("{capture_label}, période {cap_period:.1} ms");

        let opt = RenderOptions {
            lfe_to_mains: 0.5,
            room: cfg.room,
            rotate_period_sec: if cfg.rotate { 10.0 } else { 0.0 },
        };
        let renderer = match Renderer::new(
            cfg.sources.clone(),
            cap_ch,
            cfg.layout.clone(),
            rate as f32,
            opt.clone(),
        ) {
            Ok(r) => r,
            Err(e) => {
                drop(run_tx);
                let _ = cap_thread.join();
                return Err(e);
            }
        };
        let out_ch = renderer.out_channels();
        let plan = renderer.describe();
        let out_mask = cfg.layout.mask();
        let proc_ms = 1000.0 * 72.0 / rate as f64
            + 1000.0 * crate::resample::AdaptiveResampler::HALF as f64 / cap_rate as f64;

        let shared = Arc::new(Shared {
            cap_ch,
            stop: AtomicBool::new(false),
            cap_stop: AtomicBool::new(false),
            idle: AtomicBool::new(true),
            running: AtomicBool::new(true),
            gain_bits: AtomicU32::new(cfg.gain.to_bits()),
            underruns: AtomicI32::new(0),
            drops: AtomicI32::new(0),
            glitches: AtomicI32::new(0),
            last_data_ms: AtomicI32::new(-100000),
            margin_bits: AtomicU64::new(0f64.to_bits()),
            low_bits: AtomicU64::new(0f64.to_bits()),
            drift_bits: AtomicU64::new(0f64.to_bits()),
            out_buf_bits: AtomicU64::new(0f64.to_bits()),
            meters_in: std::array::from_fn(|_| AtomicU32::new(0)),
            meters_out: std::array::from_fn(|_| AtomicU32::new(0)),
            ring: SpscRing::new((cap_rate as usize * cap_ch).max(2)),
            info: Mutex::new(LiveStatus {
                warning: "Capture stereo : Windows a deja melange chaque application. Les positions 5.1 et 7.1 d'un jeu ou d'un film ne sont plus separees.".into(),
                capture_mode,
                capture_period_ms: cap_period,
                processing_ms: proc_ms,
                plan,
                ..LiveStatus::default()
            }),
            started: Instant::now(),
        });

        let mut hush = spatial3d_wasapi::Hush::new();
        if let Err(e) = hush.start(&cfg.journal) {
            drop(run_tx);
            let _ = cap_thread.join();
            return Err(e);
        }
        let hush = Arc::new(Mutex::new(hush));

        let volume = if cfg.follow_volume {
            match spatial3d_wasapi::VolumeWatch::new() {
                Ok(mut watch) => {
                    if watch.start(&cfg.output_id, &cfg.output_id).is_ok() {
                        Some(Arc::new(Mutex::new(watch)))
                    } else {
                        None
                    }
                }
                Err(_) => None,
            }
        } else {
            None
        };

        if run_tx.send((shared.clone(), hush.clone())).is_err() {
            let _ = cap_thread.join();
            return Err("fil de capture arrêté avant le démarrage".into());
        }

        let ren_shared = shared.clone();
        let ren_swap = self.renderer_swap.clone();
        let align_swap = self.align_swap.clone();
        let ren_volume = volume.clone();
        let output_id = cfg.output_id.clone();
        let exclusive = cfg.exclusive;
        let low_latency = cfg.low_latency;
        let layout_hp = cfg.layout.headphones;
        let dists: Vec<f64> = cfg.layout.speakers.iter().map(|s| s.dist as f64).collect();
        let margin_ms = cfg.margin_ms.clamp(12, 200);
        let render_thread = std::thread::spawn(move || {
            let mut renderer = renderer;
            let mut stage = LiveInputStage::new(cap_ch, cap_rate as f64, rate as f64, margin_ms);
            let mut lim = Limiter::new(rate as f64, out_ch, 0.97, 120.0, 1.5);
            let mut align = DistanceAligner::new(out_ch.max(1), rate as f64, 0.02);
            let (delay, gain_al) = distance_alignment(&dists, layout_hp);
            align.set_targets(&delay, &gain_al);
            let mut incoming = vec![0.0f32; (cap_rate as usize * cap_ch).max(1)];
            let mut in_buf = vec![0.0f32; 16384 * cap_ch];
            let mut xfade = vec![0.0f32; 16384 * out_ch.max(1)];
            let mut vol_cur = ren_volume
                .as_ref()
                .map(|v| v.lock().unwrap().gain())
                .unwrap_or(1.0);
            let mut first = true;
            let play_shared = ren_shared.clone();
            // `play` écrit le mode et la taille du tampon avant le premier appel, sur ce fil.
            let mode_seen = std::cell::UnsafeCell::new(String::new());
            let play_opt = spatial3d_wasapi::PlayOptions {
                buffer_ms: 20,
                exclusive,
                low_latency,
            };
            let buffer_frames = std::cell::UnsafeCell::new(0i32);
            let result = spatial3d_wasapi::play(
                &output_id,
                out_ch as u16,
                out_mask,
                rate as u32,
                &play_opt,
                |dst| {
                    if first {
                        first = false;
                        let frames_buf = unsafe { *buffer_frames.get() };
                        let mode = unsafe { (*mode_seen.get()).clone() };
                        ren_shared.out_buf_bits.store(
                            (1000.0 * frames_buf as f64 / rate as f64).to_bits(),
                            Ordering::Relaxed,
                        );
                        if let Some(v) = &ren_volume {
                            v.lock()
                                .unwrap()
                                .set_exclusive(mode.starts_with("exclusif"));
                        }
                        ren_shared.info.lock().unwrap().output_mode = mode;
                    }
                    let frames = dst.len() / out_ch.max(1);
                    if frames * cap_ch > in_buf.len() {
                        in_buf.resize(frames * cap_ch, 0.0);
                    }
                    let got = ren_shared.ring.pop(&mut incoming);
                    if got > 0 {
                        stage.feed(&incoming[..got]);
                    }
                    let idle =
                        ren_shared.now_ms() - ren_shared.last_data_ms.load(Ordering::Relaxed) > 100;
                    ren_shared.idle.store(idle, Ordering::Relaxed);
                    stage.produce(&mut in_buf, frames, idle);
                    feed_meters(&ren_shared.meters_in, &in_buf, frames, cap_ch);
                    renderer.process(&in_buf[..frames * cap_ch], dst, frames);
                    if frames * out_ch <= xfade.len() {
                        if let Some(mut fresh) = ren_swap.lock().unwrap().take() {
                            fresh.process(
                                &in_buf[..frames * cap_ch],
                                &mut xfade[..frames * out_ch],
                                frames,
                            );
                            let inv = 1.0 / frames.max(1) as f32;
                            for f in 0..frames {
                                let t = (f + 1) as f32 * inv;
                                for c in 0..out_ch {
                                    let i = f * out_ch + c;
                                    dst[i] += t * (xfade[i] - dst[i]);
                                }
                            }
                            renderer = fresh;
                        }
                    }
                    if let Some((delay, gain_al)) = align_swap.lock().unwrap().take() {
                        align.set_targets(&delay, &gain_al);
                    }
                    align.process(dst, frames);
                    let g = f32::from_bits(ren_shared.gain_bits.load(Ordering::Relaxed));
                    let vol_t = ren_volume
                        .as_ref()
                        .map(|v| v.lock().unwrap().gain())
                        .unwrap_or(1.0);
                    if (g - 1.0).abs() > 1e-6
                        || (vol_t - 1.0).abs() > 1e-6
                        || (vol_cur - 1.0).abs() > 1e-6
                    {
                        let step = (vol_t - vol_cur) / frames.max(1) as f32;
                        for f in 0..frames {
                            vol_cur += step;
                            let k = g * vol_cur;
                            for c in 0..out_ch {
                                dst[f * out_ch + c] *= k;
                            }
                        }
                        vol_cur = vol_t;
                    }
                    lim.process(dst, frames);
                    feed_meters(&ren_shared.meters_out, dst, frames, out_ch);
                    let dc = stage.controller();
                    ren_shared
                        .margin_bits
                        .store(dc.margin_ms().to_bits(), Ordering::Relaxed);
                    ren_shared
                        .low_bits
                        .store(dc.low_ms().to_bits(), Ordering::Relaxed);
                    ren_shared
                        .drift_bits
                        .store(dc.drift_ppm().to_bits(), Ordering::Relaxed);
                    ren_shared
                        .underruns
                        .store(stage.underruns(), Ordering::Relaxed);
                    frames
                },
                || play_shared.stop.load(Ordering::Relaxed),
                unsafe { &mut *mode_seen.get() },
                unsafe { &mut *buffer_frames.get() },
            );
            if let Err(e) = result {
                ren_shared.info.lock().unwrap().error = e;
            }
            ren_shared.cap_stop.store(true, Ordering::Relaxed);
            ren_shared.running.store(false, Ordering::Relaxed);
        });

        self.shared = Some(shared);
        self.threads = vec![cap_thread, render_thread];
        self.hush = Some(hush);
        self.volume = volume;
        self.in_ch = cap_ch;
        self.out_rate = rate;
        self.opt = opt;
        Ok(())
    }
}

#[cfg(windows)]
fn release_leftover_cable(real_id: &str) {
    if let Ok(list) = spatial3d_wasapi::list_endpoints(false) {
        if let Some(def) = list.iter().find(|e| e.is_default) {
            let cable = def.name.contains("VB-Audio Virtual Cable")
                || def.name.starts_with("CABLE Input")
                || def.name.starts_with("CABLE Output");
            if cable && !real_id.is_empty() {
                let _ = spatial3d_wasapi::set_default_endpoint(real_id);
            }
        }
    }
}
