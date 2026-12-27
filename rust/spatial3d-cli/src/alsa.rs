//! Lecture ALSA directe (hw: de préférence). Cette VM n’a aucune carte : l’ouverture échoue.

use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_uint, c_ulong};

#[repr(C)]
struct SndPcm {
    _opaque: [u8; 0],
}

const SND_PCM_STREAM_PLAYBACK: c_int = 0;
const SND_PCM_FORMAT_FLOAT_LE: c_int = 14;
const SND_PCM_ACCESS_RW_INTERLEAVED: c_int = 3;

#[link(name = "asound")]
extern "C" {
    fn snd_pcm_open(pcm: *mut *mut SndPcm, name: *const c_char, stream: c_int, mode: c_int) -> c_int;
    fn snd_pcm_set_params(
        pcm: *mut SndPcm,
        format: c_int,
        access: c_int,
        channels: c_uint,
        rate: c_uint,
        soft_resample: c_int,
        latency: c_uint,
    ) -> c_int;
    fn snd_pcm_writei(pcm: *mut SndPcm, buffer: *const f32, size: c_ulong) -> i64;
    fn snd_pcm_recover(pcm: *mut SndPcm, err: c_int, silent: c_int) -> c_int;
    fn snd_pcm_drain(pcm: *mut SndPcm) -> c_int;
    fn snd_pcm_close(pcm: *mut SndPcm) -> c_int;
    fn snd_strerror(err: c_int) -> *const c_char;
}

pub fn play_f32<F>(
    device: &str,
    channels: u32,
    rate: u32,
    latency_us: u32,
    mut pull: F,
) -> Result<(), String>
where
    F: FnMut(&mut [f32]) -> usize,
{
    unsafe {
        let name = CString::new(device).map_err(|e| e.to_string())?;
        let mut pcm: *mut SndPcm = std::ptr::null_mut();
        let err = snd_pcm_open(&mut pcm, name.as_ptr(), SND_PCM_STREAM_PLAYBACK, 0);
        if err < 0 {
            return Err(alsa_err("ouverture", err));
        }
        // soft_resample = 0 : on refuse le rééchantillonnage implicite du greffon
        let err = snd_pcm_set_params(
            pcm,
            SND_PCM_FORMAT_FLOAT_LE,
            SND_PCM_ACCESS_RW_INTERLEAVED,
            channels,
            rate,
            0,
            latency_us,
        );
        if err < 0 {
            snd_pcm_close(pcm);
            return Err(alsa_err("format float 32 / latence", err));
        }
        let period = 64usize;
        let mut buf = vec![0.0f32; period * channels as usize];
        loop {
            let frames = pull(&mut buf);
            if frames == 0 {
                break;
            }
            let mut off = 0usize;
            while off < frames {
                let n = snd_pcm_writei(
                    pcm,
                    buf[off * channels as usize..].as_ptr(),
                    (frames - off) as c_ulong,
                );
                if n < 0 {
                    let r = snd_pcm_recover(pcm, n as c_int, 1);
                    if r < 0 {
                        snd_pcm_close(pcm);
                        return Err(alsa_err("écriture", r));
                    }
                } else {
                    off += n as usize;
                }
            }
        }
        snd_pcm_drain(pcm);
        snd_pcm_close(pcm);
        Ok(())
    }
}

fn alsa_err(what: &str, err: c_int) -> String {
    unsafe {
        let s = snd_strerror(err);
        let msg = if s.is_null() {
            "erreur ALSA".into()
        } else {
            std::ffi::CStr::from_ptr(s).to_string_lossy().into_owned()
        };
        format!("{what}: {msg}")
    }
}
