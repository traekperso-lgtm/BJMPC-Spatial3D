//! Lecture ALSA directe (hw: de préférence).
//! `libasound` est chargé à l’exécution : le binaire se lie même sans la bibliothèque,
//! ce qui permet à la CI de compiler le workspace. Sans carte ni libasound, `--live` échoue proprement.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_uint, c_ulong, c_void};

#[repr(C)]
struct SndPcm {
    _opaque: [u8; 0],
}

const SND_PCM_STREAM_PLAYBACK: c_int = 0;
const SND_PCM_FORMAT_FLOAT_LE: c_int = 14;
const SND_PCM_ACCESS_RW_INTERLEAVED: c_int = 3;
const RTLD_NOW: c_int = 2;

type OpenFn = unsafe extern "C" fn(*mut *mut SndPcm, *const c_char, c_int, c_int) -> c_int;
type SetParamsFn =
    unsafe extern "C" fn(*mut SndPcm, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int;
type WriteiFn = unsafe extern "C" fn(*mut SndPcm, *const f32, c_ulong) -> i64;
type RecoverFn = unsafe extern "C" fn(*mut SndPcm, c_int, c_int) -> c_int;
type DrainFn = unsafe extern "C" fn(*mut SndPcm) -> c_int;
type CloseFn = unsafe extern "C" fn(*mut SndPcm) -> c_int;
type StrerrorFn = unsafe extern "C" fn(c_int) -> *const c_char;

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
struct Alsa {
    handle: *mut c_void,
    open: OpenFn,
    set_params: SetParamsFn,
    writei: WriteiFn,
    recover: RecoverFn,
    drain: DrainFn,
    close: CloseFn,
    strerror: StrerrorFn,
}

#[cfg(target_os = "linux")]
#[link(name = "dl")]
extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
    fn dlerror() -> *const c_char;
}

impl Alsa {
    fn load() -> Result<Self, String> {
        #[cfg(not(target_os = "linux"))]
        {
            return Err("ALSA n’est disponible que sous Linux".into());
        }
        #[cfg(target_os = "linux")]
        unsafe {
            let mut handle = std::ptr::null_mut();
            for name in ["libasound.so.2", "libasound.so"] {
                let c = CString::new(name).unwrap();
                handle = dlopen(c.as_ptr(), RTLD_NOW);
                if !handle.is_null() {
                    break;
                }
            }
            if handle.is_null() {
                return Err(format!(
                    "libasound introuvable ({})",
                    dlerror_str().unwrap_or_else(|| "dlopen".into())
                ));
            }
            let loaded = Self {
                handle,
                open: sym(handle, "snd_pcm_open")?,
                set_params: sym(handle, "snd_pcm_set_params")?,
                writei: sym(handle, "snd_pcm_writei")?,
                recover: sym(handle, "snd_pcm_recover")?,
                drain: sym(handle, "snd_pcm_drain")?,
                close: sym(handle, "snd_pcm_close")?,
                strerror: sym(handle, "snd_strerror")?,
            };
            Ok(loaded)
        }
    }

    fn err(&self, what: &str, err: c_int) -> String {
        unsafe {
            let s = (self.strerror)(err);
            let msg = if s.is_null() {
                "erreur ALSA".into()
            } else {
                CStr::from_ptr(s).to_string_lossy().into_owned()
            };
            format!("{what}: {msg}")
        }
    }
}

impl Drop for Alsa {
    fn drop(&mut self) {
        #[cfg(target_os = "linux")]
        unsafe {
            if !self.handle.is_null() {
                dlclose(self.handle);
            }
        }
    }
}

#[cfg(target_os = "linux")]
unsafe fn dlerror_str() -> Option<String> {
    let p = dlerror();
    if p.is_null() {
        None
    } else {
        Some(CStr::from_ptr(p).to_string_lossy().into_owned())
    }
}

#[cfg(target_os = "linux")]
unsafe fn sym<T>(handle: *mut c_void, name: &str) -> Result<T, String> {
    let c = CString::new(name).map_err(|e| e.to_string())?;
    let _ = dlerror();
    let p = dlsym(handle, c.as_ptr());
    if p.is_null() {
        return Err(format!(
            "symbole ALSA {name} absent ({})",
            dlerror_str().unwrap_or_else(|| "dlsym".into())
        ));
    }
    Ok(std::mem::transmute_copy(&p))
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
    let alsa = Alsa::load()?;
    unsafe {
        let name = CString::new(device).map_err(|e| e.to_string())?;
        let mut pcm: *mut SndPcm = std::ptr::null_mut();
        let err = (alsa.open)(&mut pcm, name.as_ptr(), SND_PCM_STREAM_PLAYBACK, 0);
        if err < 0 {
            return Err(alsa.err("ouverture", err));
        }
        // soft_resample = 0 : on refuse le rééchantillonnage implicite du greffon
        let err = (alsa.set_params)(
            pcm,
            SND_PCM_FORMAT_FLOAT_LE,
            SND_PCM_ACCESS_RW_INTERLEAVED,
            channels,
            rate,
            0,
            latency_us,
        );
        if err < 0 {
            (alsa.close)(pcm);
            return Err(alsa.err("format float 32 / latence", err));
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
                let n = (alsa.writei)(
                    pcm,
                    buf[off * channels as usize..].as_ptr(),
                    (frames - off) as c_ulong,
                );
                if n < 0 {
                    let r = (alsa.recover)(pcm, n as c_int, 1);
                    if r < 0 {
                        (alsa.close)(pcm);
                        return Err(alsa.err("écriture", r));
                    }
                } else {
                    off += n as usize;
                }
            }
        }
        (alsa.drain)(pcm);
        (alsa.close)(pcm);
        Ok(())
    }
}
