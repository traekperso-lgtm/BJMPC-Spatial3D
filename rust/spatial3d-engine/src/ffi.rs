//! Pont C mince. L’interface Windows reste l’hôte ; le traitement est ici.

use crate::dsp::{DistanceAligner, Limiter};
use crate::live::{LiveConfig, LiveSession};
use crate::render::{layout_from_c, speaker_matrix, RenderOptions, Renderer, Source};
use crate::resample::{AdaptiveResampler, DriftController, LiveInputStage};
use spatial3d_core::layout::Layout;
use spatial3d_core::ring::SpscRing;
use std::ffi::CString;
use std::os::raw::c_char;

fn write_err(err: *mut c_char, cap: u32, text: &str) {
    if err.is_null() || cap == 0 {
        return;
    }
    let bytes = text.as_bytes();
    let n = bytes.len().min(cap as usize - 1);
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), err as *mut u8, n);
        *err.add(n) = 0;
    }
}

#[repr(C)]
pub struct S3dSource {
    pub az: f32,
    pub el: f32,
    pub dist: f32,
    pub lfe: u8,
    pub weight_count: u32,
    pub weights: *const f32,
}

#[repr(C)]
pub struct S3dOutSpeaker {
    pub id: i32,
    pub az: f32,
    pub el: f32,
    pub dist: f32,
    pub lfe: u8,
}

fn sources_from(raw: *const S3dSource, count: u32) -> Vec<Source> {
    if raw.is_null() || count == 0 {
        return Vec::new();
    }
    let slice = unsafe { std::slice::from_raw_parts(raw, count as usize) };
    slice
        .iter()
        .map(|s| {
            let weights = if s.weights.is_null() || s.weight_count == 0 {
                Vec::new()
            } else {
                unsafe { std::slice::from_raw_parts(s.weights, s.weight_count as usize) }.to_vec()
            };
            Source {
                az: s.az,
                el: s.el,
                dist: s.dist,
                lfe: s.lfe != 0,
                weights,
                label: String::new(),
            }
        })
        .collect()
}

fn layout_from(headphones: u8, speakers: *const S3dOutSpeaker, count: u32) -> Layout {
    if headphones != 0 {
        return layout_from_c(true, &[]);
    }
    if speakers.is_null() || count == 0 {
        return Layout {
            name: "sortie".into(),
            speakers: Vec::new(),
            headphones: false,
        };
    }
    let raw = unsafe { std::slice::from_raw_parts(speakers, count as usize) };
    let mut layout = layout_from_c(
        false,
        &raw.iter()
            .map(|s| (s.az, s.el, s.dist, s.lfe != 0))
            .collect::<Vec<_>>(),
    );
    for (i, s) in raw.iter().enumerate() {
        if let Some(sp) = layout.speakers.get_mut(i) {
            sp.id = spatial3d_core::layout::ChannelId::from_i32(s.id);
        }
    }
    layout
}

#[no_mangle]
pub unsafe extern "C" fn s3d_renderer_create(
    sources: *const S3dSource,
    source_count: u32,
    in_ch: u32,
    headphones: u8,
    speakers: *const S3dOutSpeaker,
    speaker_count: u32,
    sample_rate: f32,
    room: f32,
    rotate_period: f32,
    err: *mut c_char,
    err_cap: u32,
) -> *mut Renderer {
    let layout = layout_from(headphones, speakers, speaker_count);
    let opt = RenderOptions {
        lfe_to_mains: 0.5,
        room,
        rotate_period_sec: rotate_period,
    };
    match Renderer::new(sources_from(sources, source_count), in_ch as usize, layout, sample_rate, opt) {
        Ok(r) => Box::into_raw(Box::new(r)),
        Err(e) => {
            write_err(err, err_cap, &e);
            std::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_renderer_destroy(r: *mut Renderer) {
    if !r.is_null() {
        drop(Box::from_raw(r));
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_renderer_channels(r: *const Renderer, input: *mut i32, output: *mut i32) {
    if r.is_null() {
        return;
    }
    if !input.is_null() {
        *input = (*r).in_channels() as i32;
    }
    if !output.is_null() {
        *output = (*r).out_channels() as i32;
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_renderer_process(r: *mut Renderer, input: *const f32, output: *mut f32, frames: u32) {
    if r.is_null() || input.is_null() || output.is_null() {
        return;
    }
    let eng = &mut *r;
    let n = frames as usize;
    let inp = std::slice::from_raw_parts(input, n * eng.in_channels());
    let out = std::slice::from_raw_parts_mut(output, n * eng.out_channels());
    eng.process(inp, out, n);
}

#[no_mangle]
pub unsafe extern "C" fn s3d_renderer_describe(r: *const Renderer, out: *mut c_char, cap: u32) {
    if r.is_null() {
        return;
    }
    write_err(out, cap, &(*r).describe());
}

#[no_mangle]
pub unsafe extern "C" fn s3d_speaker_matrix(
    sources: *const S3dSource,
    source_count: u32,
    in_ch: u32,
    speakers: *const S3dOutSpeaker,
    speaker_count: u32,
    out: *mut f32,
) -> i32 {
    if out.is_null() {
        return -1;
    }
    let layout = layout_from(0, speakers, speaker_count);
    let m = speaker_matrix(&sources_from(sources, source_count), in_ch as usize, &layout, 0.5);
    std::ptr::copy_nonoverlapping(m.as_ptr(), out, m.len());
    0
}

#[no_mangle]
pub extern "C" fn s3d_limiter_create(fs: f64, channels: i32) -> *mut Limiter {
    Box::into_raw(Box::new(Limiter::new(fs, channels.max(1) as usize, 0.97, 120.0, 1.5)))
}
#[no_mangle]
pub unsafe extern "C" fn s3d_limiter_destroy(p: *mut Limiter) {
    if !p.is_null() {
        drop(Box::from_raw(p));
    }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_limiter_process(p: *mut Limiter, x: *mut f32, frames: u32) {
    if p.is_null() || x.is_null() {
        return;
    }
    let lim = &mut *p;
    let n = frames as usize * 2; // channels stored internally; caller passes interleaved matching init
    let _ = n;
    // channels recovered from latency path: process uses internal ch. We need channel count.
    // Store is private; process slices by frames * ch. Reconstruct length from a side channel:
    let ch = LIM_CH.with(|c| c.get());
    let slice = std::slice::from_raw_parts_mut(x, frames as usize * ch.max(1));
    lim.process(slice, frames as usize);
}
thread_local! {
    static LIM_CH: std::cell::Cell<usize> = const { std::cell::Cell::new(2) };
}

// The limiter channel count must travel with the handle. Replace the loose thread-local
// design with a wrapper.
pub struct LimiterHandle {
    inner: Limiter,
    ch: usize,
}

#[no_mangle]
pub extern "C" fn s3d_lim_create(fs: f64, channels: i32, thr: f32) -> *mut LimiterHandle {
    let ch = channels.max(1) as usize;
    Box::into_raw(Box::new(LimiterHandle {
        inner: Limiter::new(fs, ch, if thr > 0.0 { thr } else { 0.97 }, 120.0, 1.5),
        ch,
    }))
}
#[no_mangle]
pub unsafe extern "C" fn s3d_lim_destroy(p: *mut LimiterHandle) {
    if !p.is_null() {
        drop(Box::from_raw(p));
    }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_lim_process(p: *mut LimiterHandle, x: *mut f32, frames: u32) {
    if p.is_null() || x.is_null() {
        return;
    }
    let h = &mut *p;
    let slice = std::slice::from_raw_parts_mut(x, frames as usize * h.ch);
    h.inner.process(slice, frames as usize);
}
#[no_mangle]
pub unsafe extern "C" fn s3d_lim_latency(p: *const LimiterHandle) -> i32 {
    if p.is_null() {
        0
    } else {
        (*p).inner.latency_frames() as i32
    }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_lim_reduction(p: *const LimiterHandle) -> f32 {
    if p.is_null() {
        0.0
    } else {
        (*p).inner.reduction_db()
    }
}

#[no_mangle]
pub extern "C" fn s3d_align_create(channels: i32, fs: f64) -> *mut DistanceAligner {
    Box::into_raw(Box::new(DistanceAligner::new(channels.max(1) as usize, fs, 0.02)))
}
#[no_mangle]
pub unsafe extern "C" fn s3d_align_destroy(p: *mut DistanceAligner) {
    if !p.is_null() {
        drop(Box::from_raw(p));
    }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_align_set(p: *mut DistanceAligner, delay: *const f64, gain: *const f64, n: u32) {
    if p.is_null() {
        return;
    }
    let d = if delay.is_null() { &[] } else { std::slice::from_raw_parts(delay, n as usize) };
    let g = if gain.is_null() { &[] } else { std::slice::from_raw_parts(gain, n as usize) };
    (*p).set_targets(d, g);
}
#[no_mangle]
pub unsafe extern "C" fn s3d_align_process(p: *mut DistanceAligner, io: *mut f32, frames: u32, channels: i32) {
    if p.is_null() || io.is_null() {
        return;
    }
    let slice = std::slice::from_raw_parts_mut(io, frames as usize * channels.max(1) as usize);
    (*p).process(slice, frames as usize);
}

pub struct RingHandle {
    ring: SpscRing,
}
#[no_mangle]
pub extern "C" fn s3d_ring_create(capacity: u32) -> *mut RingHandle {
    Box::into_raw(Box::new(RingHandle {
        ring: SpscRing::new(capacity as usize),
    }))
}
#[no_mangle]
pub unsafe extern "C" fn s3d_ring_destroy(p: *mut RingHandle) {
    if !p.is_null() {
        drop(Box::from_raw(p));
    }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_ring_push(p: *mut RingHandle, x: *const f32, n: u32, ch: u32) -> u32 {
    if p.is_null() || x.is_null() {
        return 0;
    }
    let slice = std::slice::from_raw_parts(x, n as usize);
    (*p).ring.push(slice, ch as usize) as u32
}
#[no_mangle]
pub unsafe extern "C" fn s3d_ring_pop(p: *mut RingHandle, dst: *mut f32, max: u32) -> u32 {
    if p.is_null() || dst.is_null() {
        return 0;
    }
    let slice = std::slice::from_raw_parts_mut(dst, max as usize);
    (*p).ring.pop(slice) as u32
}
#[no_mangle]
pub unsafe extern "C" fn s3d_ring_available(p: *const RingHandle) -> u32 {
    if p.is_null() {
        0
    } else {
        (*p).ring.available() as u32
    }
}

pub struct ResamplerHandle {
    rs: AdaptiveResampler,
}
#[no_mangle]
pub extern "C" fn s3d_rs_create(channels: i32) -> *mut ResamplerHandle {
    Box::into_raw(Box::new(ResamplerHandle {
        rs: AdaptiveResampler::new(channels.max(1) as usize),
    }))
}
#[no_mangle]
pub unsafe extern "C" fn s3d_rs_destroy(p: *mut ResamplerHandle) {
    if !p.is_null() {
        drop(Box::from_raw(p));
    }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_rs_ratio(p: *mut ResamplerHandle, ratio: f64) {
    if !p.is_null() {
        (*p).rs.set_nominal_ratio(ratio);
    }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_rs_push(p: *mut ResamplerHandle, x: *const f32, frames: u32, ch: u32) {
    if p.is_null() || x.is_null() {
        return;
    }
    let slice = std::slice::from_raw_parts(x, frames as usize * ch as usize);
    (*p).rs.push(slice);
}
#[no_mangle]
pub unsafe extern "C" fn s3d_rs_available(p: *const ResamplerHandle) -> f64 {
    if p.is_null() {
        0.0
    } else {
        (*p).rs.available()
    }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_rs_pull(p: *mut ResamplerHandle, out: *mut f32, frames: u32, ch: u32, ratio: f64) -> u32 {
    if p.is_null() || out.is_null() {
        return 0;
    }
    let slice = std::slice::from_raw_parts_mut(out, frames as usize * ch as usize);
    (*p).rs.pull(slice, frames as usize, ratio) as u32
}
#[no_mangle]
pub unsafe extern "C" fn s3d_rs_reset(p: *mut ResamplerHandle) {
    if !p.is_null() {
        (*p).rs.reset();
    }
}

#[no_mangle]
pub extern "C" fn s3d_drift_create(in_rate: f64, out_rate: f64, margin_ms: f64) -> *mut DriftController {
    Box::into_raw(Box::new(DriftController::new(in_rate, out_rate, margin_ms, 200.0)))
}
#[no_mangle]
pub unsafe extern "C" fn s3d_drift_destroy(p: *mut DriftController) {
    if !p.is_null() {
        drop(Box::from_raw(p));
    }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_drift_update(p: *mut DriftController, residual: f64, frames: u32) -> f64 {
    if p.is_null() {
        1.0
    } else {
        (*p).update(residual, frames as usize)
    }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_drift_underrun(p: *mut DriftController) {
    if !p.is_null() {
        (*p).on_underrun();
    }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_drift_ratio(p: *const DriftController) -> f64 {
    if p.is_null() { 1.0 } else { (*p).ratio() }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_drift_ppm(p: *const DriftController) -> f64 {
    if p.is_null() { 0.0 } else { (*p).ppm() }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_drift_est(p: *const DriftController) -> f64 {
    if p.is_null() { 0.0 } else { (*p).drift_ppm() }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_drift_margin_frames(p: *const DriftController) -> f64 {
    if p.is_null() { 0.0 } else { (*p).margin_frames() }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_drift_low_ms(p: *const DriftController) -> f64 {
    if p.is_null() {
        0.0
    } else {
        (*p).low_ms()
    }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_drift_margin_ms(p: *const DriftController) -> f64 {
    if p.is_null() { 0.0 } else { (*p).margin_ms() }
}

pub struct StageHandle {
    st: LiveInputStage,
    ch: usize,
}
#[no_mangle]
pub extern "C" fn s3d_stage_create(ch: i32, in_rate: f64, out_rate: f64, margin_ms: i32) -> *mut StageHandle {
    let ch = ch.max(1) as usize;
    Box::into_raw(Box::new(StageHandle {
        st: LiveInputStage::new(ch, in_rate, out_rate, margin_ms),
        ch,
    }))
}
#[no_mangle]
pub unsafe extern "C" fn s3d_stage_destroy(p: *mut StageHandle) {
    if !p.is_null() {
        drop(Box::from_raw(p));
    }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_stage_feed(p: *mut StageHandle, x: *const f32, frames: u32) {
    if p.is_null() || x.is_null() {
        return;
    }
    let h = &mut *p;
    let slice = std::slice::from_raw_parts(x, frames as usize * h.ch);
    h.st.feed(slice);
}
#[no_mangle]
pub unsafe extern "C" fn s3d_stage_produce(p: *mut StageHandle, out: *mut f32, frames: u32, idle: u8) {
    if p.is_null() || out.is_null() {
        return;
    }
    let h = &mut *p;
    let slice = std::slice::from_raw_parts_mut(out, frames as usize * h.ch);
    h.st.produce(slice, frames as usize, idle != 0);
}
#[no_mangle]
pub unsafe extern "C" fn s3d_stage_underruns(p: *const StageHandle) -> i32 {
    if p.is_null() { 0 } else { (*p).st.underruns() }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_stage_drops(p: *const StageHandle) -> i32 {
    if p.is_null() { 0 } else { (*p).st.drops() }
}

#[repr(C)]
pub struct S3dLiveConfig {
    pub output_id: *const u8,
    pub output_id_len: u32,
    pub sample_rate: i32,
    pub headphones: u8,
    pub speakers: *const S3dOutSpeaker,
    pub speaker_count: u32,
    pub sources: *const S3dSource,
    pub source_count: u32,
    pub in_ch: u32,
    pub room: f32,
    pub rotate: u8,
    pub gain: f32,
    pub margin_ms: i32,
    pub exclusive: u8,
    pub low_latency: u8,
    pub follow_volume: u8,
    pub journal: *const u8,
    pub journal_len: u32,
}

fn utf8(ptr: *const u8, len: u32) -> String {
    if ptr.is_null() || len == 0 {
        return String::new();
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
    String::from_utf8_lossy(bytes).into_owned()
}

#[no_mangle]
pub extern "C" fn s3d_live_create() -> *mut LiveSession {
    Box::into_raw(Box::new(LiveSession::new()))
}
#[no_mangle]
pub unsafe extern "C" fn s3d_live_destroy(p: *mut LiveSession) {
    if !p.is_null() {
        drop(Box::from_raw(p));
    }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_live_start(p: *mut LiveSession, cfg: *const S3dLiveConfig, err: *mut c_char, err_cap: u32) -> i32 {
    if p.is_null() || cfg.is_null() {
        write_err(err, err_cap, "configuration absente");
        return -1;
    }
    let c = &*cfg;
    let layout = layout_from(c.headphones, c.speakers, c.speaker_count);
    let live = LiveConfig {
        output_id: utf8(c.output_id, c.output_id_len),
        sample_rate: c.sample_rate,
        layout,
        sources: sources_from(c.sources, c.source_count),
        room: c.room,
        rotate: c.rotate != 0,
        gain: c.gain,
        margin_ms: c.margin_ms,
        exclusive: c.exclusive != 0,
        low_latency: c.low_latency != 0,
        follow_volume: c.follow_volume != 0,
        journal: utf8(c.journal, c.journal_len),
    };
    match (*p).start(live) {
        Ok(()) => 0,
        Err(e) => {
            write_err(err, err_cap, &e);
            -1
        }
    }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_live_stop(p: *mut LiveSession) {
    if !p.is_null() {
        (*p).stop();
    }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_live_gain(p: *mut LiveSession, gain: f32) {
    if !p.is_null() {
        (*p).set_gain(gain);
    }
}
#[no_mangle]
pub unsafe extern "C" fn s3d_live_meters(p: *mut LiveSession, input: *mut f32, output: *mut f32) {
    if p.is_null() {
        return;
    }
    let mut inn = [0.0f32; 32];
    let mut out = [0.0f32; 32];
    (*p).meters(&mut inn, &mut out);
    if !input.is_null() {
        std::ptr::copy_nonoverlapping(inn.as_ptr(), input, 32);
    }
    if !output.is_null() {
        std::ptr::copy_nonoverlapping(out.as_ptr(), output, 32);
    }
}

#[repr(C)]
pub struct S3dLiveStatus {
    pub running: u8,
    pub idle: u8,
    pub margin_ms: f64,
    pub low_ms: f64,
    pub drift_ppm: f64,
    pub underruns: i32,
    pub drops: i32,
    pub capture_glitches: i32,
    pub capture_period_ms: f64,
    pub processing_ms: f64,
    pub output_buffer_ms: f64,
    pub total_latency_ms: f64,
    pub follow_volume: u8,
    pub windows_muted: u8,
    pub windows_volume_db: f64,
    pub windows_volume_pct: f64,
    pub volume_digital: u8,
    pub error: [c_char; 256],
    pub warning: [c_char; 256],
    pub output_mode: [c_char; 128],
    pub capture_mode: [c_char; 128],
    pub plan: [c_char; 1024],
}

fn fill_text(dst: &mut [c_char], text: &str) {
    dst.fill(0);
    let n = text.len().min(dst.len() - 1);
    for (i, b) in text.as_bytes().iter().take(n).enumerate() {
        dst[i] = *b as c_char;
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_live_status(p: *mut LiveSession, out: *mut S3dLiveStatus) {
    if p.is_null() || out.is_null() {
        return;
    }
    let st = (*p).status();
    let o = &mut *out;
    o.running = st.running as u8;
    o.idle = st.idle as u8;
    o.margin_ms = st.margin_ms;
    o.low_ms = st.low_ms;
    o.drift_ppm = st.drift_ppm;
    o.underruns = st.underruns;
    o.drops = st.drops;
    o.capture_glitches = st.capture_glitches;
    o.capture_period_ms = st.capture_period_ms;
    o.processing_ms = st.processing_ms;
    o.output_buffer_ms = st.output_buffer_ms;
    o.total_latency_ms = st.total_latency_ms;
    o.follow_volume = st.follow_volume as u8;
    o.windows_muted = st.windows_muted as u8;
    o.windows_volume_db = st.windows_volume_db;
    o.windows_volume_pct = st.windows_volume_pct;
    o.volume_digital = st.volume_digital as u8;
    fill_text(&mut o.error, &st.error);
    fill_text(&mut o.warning, &st.warning);
    fill_text(&mut o.output_mode, &st.output_mode);
    fill_text(&mut o.capture_mode, &st.capture_mode);
    fill_text(&mut o.plan, &st.plan);
}

#[no_mangle]
pub unsafe extern "C" fn s3d_live_replace(
    p: *mut LiveSession,
    headphones: u8,
    speakers: *const S3dOutSpeaker,
    speaker_count: u32,
    sources: *const S3dSource,
    source_count: u32,
) -> i32 {
    if p.is_null() {
        return -1;
    }
    let layout = layout_from(headphones, speakers, speaker_count);
    match (*p).replace_renderer(layout, sources_from(sources, source_count)) {
        Ok(()) => 0,
        Err(_) => -1,
    }
}

// silence unused import if CString unused
#[allow(dead_code)]
fn _keep() {
    let _ = CString::new("");
}
