//! Interface C pour l'hôte Windows, le temps que toute la chaîne soit appelée depuis Rust.

use crate::devices::{list_endpoints, EndpointInfo};
use std::ffi::c_char;

const ID_CAP: usize = 128;
const NAME_CAP: usize = 128;

#[repr(C)]
pub struct S3dEndpoint {
    pub id: [u16; ID_CAP],
    pub name: [c_char; NAME_CAP],
    pub capture: u8,
    pub is_default: u8,
    pub headphones: u8,
    pub mix_channels: i32,
    pub mix_rate: i32,
    pub mix_mask: u32,
    pub physical_mask: u32,
    pub form_factor: i32,
}

fn copy_utf16(dst: &mut [u16], src: &str) {
    dst.fill(0);
    for (i, unit) in src.encode_utf16().take(dst.len() - 1).enumerate() {
        dst[i] = unit;
    }
}

fn copy_utf8(dst: &mut [c_char], src: &str) {
    dst.fill(0);
    let bytes = src.as_bytes();
    let n = bytes.len().min(dst.len() - 1);
    for i in 0..n {
        dst[i] = bytes[i] as c_char;
    }
}

fn write_endpoint(dst: &mut S3dEndpoint, src: &EndpointInfo) {
    copy_utf16(&mut dst.id, &src.id);
    copy_utf8(&mut dst.name, &src.name);
    dst.capture = src.capture as u8;
    dst.is_default = src.is_default as u8;
    dst.headphones = src.headphones as u8;
    dst.mix_channels = src.mix_channels;
    dst.mix_rate = src.mix_rate;
    dst.mix_mask = src.mix_mask;
    dst.physical_mask = src.physical_mask;
    dst.form_factor = src.form_factor;
}

pub type S3dPullFn = unsafe extern "C" fn(*mut std::ffi::c_void, *mut f32, u32) -> u32;
pub type S3dStopFn = unsafe extern "C" fn(*mut std::ffi::c_void) -> u8;

unsafe fn read_id(id: *const u16) -> String {
    if id.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while *id.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(id, len))
}

fn fail(err: *mut c_char, err_cap: u32, text: &str) -> i32 {
    write_text(err, err_cap, text);
    -1
}

fn write_text(dst: *mut c_char, cap: u32, text: &str) {
    if dst.is_null() || cap == 0 {
        return;
    }
    unsafe {
        let n = text.len().min(cap as usize - 1);
        std::ptr::copy_nonoverlapping(text.as_ptr(), dst as *mut u8, n);
        *dst.add(n) = 0;
    }
}

/// Lecture bloquante. `pull` remplit des trames float entrelacées. Renvoie 0 si tout s'est bien passé.
#[no_mangle]
pub unsafe extern "C" fn s3d_wasapi_play(
    id: *const u16,
    channels: u32,
    mask: u32,
    rate: u32,
    buffer_ms: i32,
    exclusive: u8,
    low_latency: u8,
    pull: S3dPullFn,
    stop: S3dStopFn,
    ctx: *mut std::ffi::c_void,
    err: *mut c_char,
    err_cap: u32,
    mode: *mut c_char,
    mode_cap: u32,
    buffer_frames: *mut i32,
) -> i32 {
    let id = read_id(id);
    let opt = crate::render::PlayOptions {
        buffer_ms,
        exclusive: exclusive != 0,
        low_latency: low_latency != 0,
    };
    let mut mode_text = String::new();
    let mut frames = 0i32;
    let result = crate::render::play(
        &id,
        channels as u16,
        mask,
        rate,
        &opt,
        |dst| pull(ctx, dst.as_mut_ptr(), (dst.len() / channels.max(1) as usize) as u32) as usize,
        || stop(ctx) != 0,
        &mut mode_text,
        &mut frames,
    );
    write_text(mode, mode_cap, &mode_text);
    if !buffer_frames.is_null() {
        *buffer_frames = frames;
    }
    match result {
        Ok(()) => 0,
        Err(e) => {
            write_text(err, err_cap, &e);
            -1
        }
    }
}

/// Remplit `out` et renvoie le nombre d'entrées écrites, ou un code négatif.
#[no_mangle]
pub unsafe extern "C" fn s3d_wasapi_list(capture: u8, out: *mut S3dEndpoint, cap: u32) -> i32 {
    if out.is_null() || cap == 0 {
        return -1;
    }
    match list_endpoints(capture != 0) {
        Ok(list) => {
            let n = list.len().min(cap as usize);
            for i in 0..n {
                write_endpoint(&mut *out.add(i), &list[i]);
            }
            n as i32
        }
        Err(_) => -2,
    }
}

pub type S3dSinkFn = unsafe extern "C" fn(*mut std::ffi::c_void, *const f32, u32, u8, u8);

#[no_mangle]
pub unsafe extern "C" fn s3d_wasapi_capture_open(
    id: *const u16,
    buffer_ms: i32,
    low_latency: u8,
    err: *mut c_char,
    err_cap: u32,
) -> *mut std::ffi::c_void {
    match crate::capture::Capture::open(&read_id(id), buffer_ms, low_latency != 0) {
        Ok(capture) => Box::into_raw(Box::new(capture)) as *mut _,
        Err(text) => {
            write_text(err, err_cap, &text);
            std::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_wasapi_capture_info(
    handle: *mut std::ffi::c_void,
    channels: *mut i32,
    rate: *mut i32,
    mask: *mut u32,
    period_ms: *mut f64,
    mode: *mut c_char,
    mode_cap: u32,
) {
    if handle.is_null() {
        return;
    }
    let capture = &*(handle as *mut crate::capture::Capture);
    if !channels.is_null() {
        *channels = capture.channels;
    }
    if !rate.is_null() {
        *rate = capture.rate;
    }
    if !mask.is_null() {
        *mask = capture.mask;
    }
    if !period_ms.is_null() {
        *period_ms = capture.period_ms;
    }
    write_text(mode, mode_cap, &capture.mode);
}

#[no_mangle]
pub unsafe extern "C" fn s3d_wasapi_capture_run(
    handle: *mut std::ffi::c_void,
    sink: S3dSinkFn,
    stop: S3dStopFn,
    ctx: *mut std::ffi::c_void,
    err: *mut c_char,
    err_cap: u32,
) -> i32 {
    if handle.is_null() {
        return fail(err, err_cap, "Capture non ouverte");
    }
    let capture = &mut *(handle as *mut crate::capture::Capture);
    let channels = capture.channels.max(1) as usize;
    match capture.run(
        |data, silent, discontinuity| {
            sink(
                ctx,
                data.as_ptr(),
                (data.len() / channels) as u32,
                silent as u8,
                discontinuity as u8,
            )
        },
        || stop(ctx) != 0,
    ) {
        Ok(()) => 0,
        Err(text) => fail(err, err_cap, &text),
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_wasapi_capture_close(handle: *mut std::ffi::c_void) {
    if !handle.is_null() {
        drop(Box::from_raw(handle as *mut crate::capture::Capture));
    }
}

#[no_mangle]
pub extern "C" fn s3d_process_loopback_available() -> u8 {
    crate::loopback::process_loopback_available() as u8
}

#[no_mangle]
pub unsafe extern "C" fn s3d_loopback_open(rate: i32, err: *mut c_char, err_cap: u32) -> *mut std::ffi::c_void {
    match crate::loopback::Loopback::open(rate) {
        Ok(capture) => Box::into_raw(Box::new(capture)) as *mut _,
        Err(text) => {
            write_text(err, err_cap, &text);
            std::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_loopback_info(
    handle: *mut std::ffi::c_void,
    channels: *mut i32,
    rate: *mut i32,
    period_ms: *mut f64,
    mode: *mut c_char,
    mode_cap: u32,
) {
    if handle.is_null() {
        return;
    }
    let capture = &*(handle as *mut crate::loopback::Loopback);
    if !channels.is_null() {
        *channels = capture.channels;
    }
    if !rate.is_null() {
        *rate = capture.rate;
    }
    if !period_ms.is_null() {
        *period_ms = capture.period_ms;
    }
    write_text(mode, mode_cap, &capture.mode);
}

#[no_mangle]
pub unsafe extern "C" fn s3d_loopback_run(
    handle: *mut std::ffi::c_void,
    sink: S3dSinkFn,
    stop: S3dStopFn,
    ctx: *mut std::ffi::c_void,
    err: *mut c_char,
    err_cap: u32,
) -> i32 {
    if handle.is_null() {
        return fail(err, err_cap, "Capture non ouverte");
    }
    let capture = &mut *(handle as *mut crate::loopback::Loopback);
    match capture.run(
        |data, silent, discontinuity| {
            sink(ctx, data.as_ptr(), (data.len() / 2) as u32, silent as u8, discontinuity as u8)
        },
        || stop(ctx) != 0,
    ) {
        Ok(()) => 0,
        Err(text) => fail(err, err_cap, &text),
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_loopback_close(handle: *mut std::ffi::c_void) {
    if !handle.is_null() {
        drop(Box::from_raw(handle as *mut crate::loopback::Loopback));
    }
}

#[no_mangle]
pub extern "C" fn s3d_hush_new() -> *mut std::ffi::c_void {
    Box::into_raw(Box::new(crate::hush::Hush::new())) as *mut _
}

#[no_mangle]
pub unsafe extern "C" fn s3d_hush_start(handle: *mut std::ffi::c_void, journal: *const u16, err: *mut c_char, err_cap: u32) -> i32 {
    if handle.is_null() {
        return fail(err, err_cap, "Journal des sessions indisponible");
    }
    let hush = &mut *(handle as *mut crate::hush::Hush);
    match hush.start(&read_id(journal)) {
        Ok(()) => 0,
        Err(text) => fail(err, err_cap, &text),
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_hush_stop(handle: *mut std::ffi::c_void) {
    if !handle.is_null() {
        (*(handle as *mut crate::hush::Hush)).stop();
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_hush_gain(handle: *mut std::ffi::c_void) -> f32 {
    if handle.is_null() {
        1.0
    } else {
        (*(handle as *mut crate::hush::Hush)).gain()
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_hush_free(handle: *mut std::ffi::c_void) {
    if !handle.is_null() {
        drop(Box::from_raw(handle as *mut crate::hush::Hush));
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_hush_restore(journal: *const u16) {
    crate::hush::restore(&read_id(journal));
}

#[no_mangle]
pub extern "C" fn s3d_volume_new() -> *mut std::ffi::c_void {
    match crate::volume::VolumeWatch::new() {
        Ok(watch) => Box::into_raw(Box::new(watch)) as *mut _,
        Err(_) => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_volume_start(
    handle: *mut std::ffi::c_void,
    cable: *const u16,
    output: *const u16,
    err: *mut c_char,
    err_cap: u32,
) -> i32 {
    if handle.is_null() {
        return fail(err, err_cap, "Volume Windows inaccessible");
    }
    match (*(handle as *mut crate::volume::VolumeWatch)).start(&read_id(cable), &read_id(output)) {
        Ok(()) => 0,
        Err(text) => fail(err, err_cap, &text),
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_volume_stop(handle: *mut std::ffi::c_void) {
    if !handle.is_null() {
        (*(handle as *mut crate::volume::VolumeWatch)).stop();
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_volume_set_exclusive(handle: *mut std::ffi::c_void, on: u8) {
    if !handle.is_null() {
        (*(handle as *mut crate::volume::VolumeWatch)).set_exclusive(on != 0);
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_volume_gain(handle: *mut std::ffi::c_void) -> f32 {
    if handle.is_null() { 1.0 } else { (*(handle as *mut crate::volume::VolumeWatch)).gain() }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_volume_muted(handle: *mut std::ffi::c_void) -> u8 {
    if handle.is_null() { 0 } else { (*(handle as *mut crate::volume::VolumeWatch)).muted() as u8 }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_volume_db(handle: *mut std::ffi::c_void) -> f32 {
    if handle.is_null() { 0.0 } else { (*(handle as *mut crate::volume::VolumeWatch)).level_db() }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_volume_percent(handle: *mut std::ffi::c_void) -> f32 {
    if handle.is_null() { 100.0 } else { (*(handle as *mut crate::volume::VolumeWatch)).level_percent() }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_volume_digital(handle: *mut std::ffi::c_void) -> u8 {
    if handle.is_null() { 0 } else { (*(handle as *mut crate::volume::VolumeWatch)).digital() as u8 }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_volume_free(handle: *mut std::ffi::c_void) {
    if !handle.is_null() {
        drop(Box::from_raw(handle as *mut crate::volume::VolumeWatch));
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_set_default_endpoint(id: *const u16, err: *mut c_char, err_cap: u32) -> i32 {
    match crate::policy::set_default_endpoint(&read_id(id)) {
        Ok(()) => 0,
        Err(text) => fail(err, err_cap, &text),
    }
}

#[no_mangle]
pub unsafe extern "C" fn s3d_set_endpoint_71(id: *const u16, capture: u8, rate: i32, err: *mut c_char, err_cap: u32) -> i32 {
    match crate::policy::set_endpoint_71(&read_id(id), capture != 0, rate) {
        Ok(()) => 0,
        Err(text) => fail(err, err_cap, &text),
    }
}

#[no_mangle]
pub extern "C" fn s3d_prepare_process_for_audio() {
    crate::process::prepare();
}
