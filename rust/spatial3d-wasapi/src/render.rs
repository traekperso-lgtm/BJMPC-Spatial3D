//! Lecture WASAPI : partagé, IAudioClient3, ou exclusif, au plus près du pilote.

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioClient, IAudioClient3, IAudioRenderClient, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED, AUDCLNT_E_DEVICE_IN_USE,
    AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED, AUDCLNT_SHAREMODE_EXCLUSIVE, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, WAVEFORMATEXTENSIBLE, WAVEFORMATEX,
};
use windows::Win32::Media::KernelStreaming::KSDATAFORMAT_SUBTYPE_PCM;
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, WaitForSingleObject,
};

const AUTOCONVERT: u32 = 0x8000_0000;
const SRC_QUALITY: u32 = 0x0800_0000;

pub struct PlayOptions {
    pub buffer_ms: i32,
    pub exclusive: bool,
    pub low_latency: bool,
}

struct ComGuard(bool);
impl ComGuard {
    fn new() -> Self {
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

struct Event(HANDLE);
impl Drop for Event {
    fn drop(&mut self) {
        if !self.0 .0.is_null() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct ExclFmt {
    bits: u16,
    valid: u16,
    float: bool,
}

fn wide(id: &str) -> Vec<u16> {
    id.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn open_device(id: &str) -> windows::core::Result<IMMDevice> {
    let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    if id.is_empty() {
        enumerator.GetDefaultAudioEndpoint(eRender, eConsole)
    } else {
        let w = wide(id);
        enumerator.GetDevice(PCWSTR(w.as_ptr()))
    }
}

fn make_format(channels: u16, mask: u32, rate: u32, f: ExclFmt) -> WAVEFORMATEXTENSIBLE {
    let block = channels * (f.bits / 8);
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: 0xFFFE,
            nChannels: channels,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * block as u32,
            nBlockAlign: block,
            wBitsPerSample: f.bits,
            cbSize: 22,
        },
        Samples: windows::Win32::Media::Audio::WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: f.valid,
        },
        dwChannelMask: mask,
        SubFormat: if f.float {
            KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
        } else {
            KSDATAFORMAT_SUBTYPE_PCM
        },
    }
}

fn convert_out(src: &[f32], dst: &mut [u8], f: ExclFmt, rng: &mut u32) {
    let mut next = || {
        *rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
        (*rng >> 8) as f32 / 16_777_216.0
    };
    for (i, sample) in src.iter().enumerate() {
        let v = sample.clamp(-1.0, 1.0);
        if f.float {
            dst[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        } else if f.bits == 16 {
            let d = (next() - next()) / 32768.0;
            let s = ((v + d).clamp(-1.0, 1.0) * 32767.0).round() as i16;
            dst[i * 2..i * 2 + 2].copy_from_slice(&s.to_le_bytes());
        } else if f.bits == 24 {
            let s = (v * 8_388_607.0).round() as i32;
            dst[i * 3] = (s & 0xFF) as u8;
            dst[i * 3 + 1] = ((s >> 8) & 0xFF) as u8;
            dst[i * 3 + 2] = ((s >> 16) & 0xFF) as u8;
        } else {
            let s = (v as f64 * 2_147_483_647.0).clamp(-2_147_483_647.0, 2_147_483_647.0) as i32;
            dst[i * 4..i * 4 + 4].copy_from_slice(&s.to_le_bytes());
        }
    }
}

unsafe fn init_exclusive(
    dev: &IMMDevice,
    client: &mut IAudioClient,
    channels: u16,
    mask: u32,
    rate: u32,
    event: HANDLE,
    min_period: bool,
) -> Result<ExclFmt, String> {
    let candidates = [
        ExclFmt { bits: 32, valid: 32, float: true },
        ExclFmt { bits: 32, valid: 24, float: false },
        ExclFmt { bits: 24, valid: 24, float: false },
        ExclFmt { bits: 16, valid: 16, float: false },
    ];
    let mut chosen = None;
    let mut format = make_format(channels, mask, rate, candidates[0]);
    for cand in candidates {
        format = make_format(channels, mask, rate, cand);
        let hr = client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, &format.Format, None);
        if hr.is_ok() {
            chosen = Some(cand);
            break;
        }
    }
    let chosen = chosen.ok_or_else(|| format!("format {channels} canaux / {rate} Hz refuse en exclusif"))?;
    let mut def = 0i64;
    let mut min = 0i64;
    let _ = client.GetDevicePeriod(Some(&mut def), Some(&mut min));
    if min_period && min > 0 {
        def = min;
    }
    if def <= 0 {
        def = 100_000;
    }
    let mut hr = client.Initialize(
        AUDCLNT_SHAREMODE_EXCLUSIVE,
        AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
        def,
        def,
        &format.Format,
        None,
    );
    if hr.as_ref().err().map(|e| e.code()) == Some(AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED) {
        let frames = client.GetBufferSize().unwrap_or(0);
        def = (10_000_000.0 * frames as f64 / rate as f64 + 0.5) as i64;
        *client = dev.Activate::<IAudioClient>(CLSCTX_ALL, None).map_err(|e| e.to_string())?;
        hr = client.Initialize(
            AUDCLNT_SHAREMODE_EXCLUSIVE,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            def,
            def,
            &format.Format,
            None,
        );
    }
    if let Err(e) = hr {
        let why = if e.code() == AUDCLNT_E_DEVICE_IN_USE {
            "carte deja utilisee par une autre application".into()
        } else if e.code() == AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED {
            "mode exclusif interdit dans les proprietes de la carte".into()
        } else {
            e.to_string()
        };
        return Err(why);
    }
    client.SetEventHandle(event).map_err(|e| e.to_string())?;
    Ok(chosen)
}

unsafe fn same_as_mix(mix: *const WAVEFORMATEX, channels: u16, mask: u32, rate: u32) -> bool {
    if mix.is_null() {
        return false;
    }
    let m = &*mix;
    if m.nChannels != channels || m.nSamplesPerSec != rate || m.wBitsPerSample != 32 {
        return false;
    }
    if m.wFormatTag == 3 {
        return true;
    }
    if m.wFormatTag != 0xFFFE || m.cbSize < 22 {
        return false;
    }
    let ext = mix as *const WAVEFORMATEXTENSIBLE;
    let sub = std::ptr::addr_of!((*ext).SubFormat).read_unaligned();
    let channel_mask = std::ptr::addr_of!((*ext).dwChannelMask).read_unaligned();
    sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT && channel_mask == mask
}

pub fn play<F, S>(
    id: &str,
    channels: u16,
    mask: u32,
    rate: u32,
    opt: &PlayOptions,
    mut pull: F,
    stop: S,
    mode_info: &mut String,
    buffer_frames: &mut i32,
) -> Result<(), String>
where
    F: FnMut(&mut [f32]) -> usize,
    S: Fn() -> bool,
{
    let _com = ComGuard::new();
    let mut task = 0u32;
    let mmcss = unsafe { AvSetMmThreadCharacteristicsW(windows::core::w!("Pro Audio"), &mut task) }.ok();
    let result = unsafe { play_inner(id, channels, mask, rate, opt, &mut pull, &stop, mode_info, buffer_frames) };
    if let Some(h) = mmcss {
        unsafe {
            let _ = AvRevertMmThreadCharacteristics(h);
        }
    }
    result
}

unsafe fn play_inner<F, S>(
    id: &str,
    channels: u16,
    mask: u32,
    rate: u32,
    opt: &PlayOptions,
    pull: &mut F,
    stop: &S,
    mode_info: &mut String,
    buffer_frames: &mut i32,
) -> Result<(), String>
where
    F: FnMut(&mut [f32]) -> usize,
    S: Fn() -> bool,
{
    let dev = open_device(id).map_err(|e| format!("Peripherique de sortie introuvable ({e})"))?;
    let mut client: IAudioClient = dev
        .Activate(CLSCTX_ALL, None)
        .map_err(|e| format!("Activation IAudioClient impossible ({e})"))?;
    let event = Event(CreateEventW(None, false, false, None).map_err(|e| e.to_string())?);

    let mut exclusive = false;
    let mut xf = ExclFmt { bits: 32, valid: 32, float: true };
    let mut mode = String::new();
    if opt.exclusive {
        match init_exclusive(&dev, &mut client, channels, mask, rate, event.0, opt.low_latency) {
            Ok(fmt) => {
                exclusive = true;
                xf = fmt;
            }
            Err(why) => {
                mode = format!("partagé (exclusif impossible : {why})");
                client = dev
                    .Activate(CLSCTX_ALL, None)
                    .map_err(|e| format!("Activation IAudioClient impossible ({e})"))?;
            }
        }
    }

    let mut ll_period = 0u32;
    if !exclusive {
        let mut low = false;
        if opt.low_latency {
            if let Ok(mix) = client.GetMixFormat() {
                if same_as_mix(mix, channels, mask, rate) {
                    if let Ok(client3) = client.cast::<IAudioClient3>() {
                        let mut def = 0;
                        let mut fund = 0;
                        let mut min = 0;
                        let mut max = 0;
                        if client3
                            .GetSharedModeEnginePeriod(&*mix, &mut def, &mut fund, &mut min, &mut max)
                            .is_ok()
                            && min > 0
                            && min < def
                            && client3
                                .InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, min, &*mix, None)
                                .is_ok()
                        {
                            low = true;
                            ll_period = min;
                        }
                    }
                }
                CoTaskMemFree(Some(mix as *const _));
            }
            if !low {
                client = dev
                    .Activate(CLSCTX_ALL, None)
                    .map_err(|e| format!("Activation IAudioClient impossible ({e})"))?;
            }
        }
        if !low {
            let format = make_format(channels, mask, rate, ExclFmt { bits: 32, valid: 32, float: true });
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUTOCONVERT | SRC_QUALITY,
                    opt.buffer_ms as i64 * 10_000,
                    0,
                    &format.Format,
                    None,
                )
                .map_err(|e| format!("Initialisation du flux de sortie refusee ({e})"))?;
        }
        client.SetEventHandle(event.0).map_err(|e| e.to_string())?;
        if mode.is_empty() {
            mode = if low { "partagé faible latence (IAudioClient3)".into() } else { "partagé".into() };
        }
    }

    let frames = client.GetBufferSize().map_err(|e| e.to_string())?;
    *buffer_frames = frames as i32;
    *mode_info = if exclusive {
        format!(
            "exclusif — {} {} bits, {rate} Hz, {channels} canaux, période {:.1} ms (directement à la carte son)",
            if xf.float { "flottant" } else { "entier" },
            xf.valid,
            1000.0 * frames as f64 / rate as f64
        )
    } else if ll_period > 0 {
        format!(
            "{mode} — flottant 32 bits, {rate} Hz, {channels} canaux, période {:.1} ms, tampon {:.1} ms (via le mélangeur de Windows)",
            1000.0 * ll_period as f64 / rate as f64,
            1000.0 * frames as f64 / rate as f64
        )
    } else {
        format!(
            "{mode} — flottant 32 bits, {rate} Hz, {channels} canaux, tampon {:.0} ms (via le mélangeur de Windows)",
            1000.0 * frames as f64 / rate as f64
        )
    };

    let render: IAudioRenderClient = client.GetService().map_err(|e| format!("Service de rendu indisponible ({e})"))?;
    let ch = channels as usize;
    let mut tmp = Vec::<f32>::new();
    let mut raw = Vec::<u8>::new();
    let mut rng = 12345u32;
    let ended = std::cell::Cell::new(false);
    let direct = !exclusive || (xf.float && xf.bits == 32);

    let mut fill = |count: u32| -> Result<(), String> {
        let ptr = render.GetBuffer(count).map_err(|e| e.to_string())?;
        let samples = count as usize * ch;
        if direct {
            let out = std::slice::from_raw_parts_mut(ptr as *mut f32, samples);
            let got = if ended.get() { 0 } else { pull(out) };
            if got < count as usize {
                out[got * ch..].fill(0.0);
                if got == 0 {
                    ended.set(true);
                }
            }
        } else {
            tmp.resize(samples, 0.0);
            let got = if ended.get() { 0 } else { pull(&mut tmp) };
            if got < count as usize {
                tmp[got * ch..].fill(0.0);
                if got == 0 {
                    ended.set(true);
                }
            }
            let bytes = samples * (xf.bits as usize / 8);
            raw.resize(bytes, 0);
            convert_out(&tmp, &mut raw, xf, &mut rng);
            std::ptr::copy_nonoverlapping(raw.as_ptr(), ptr, bytes);
        }
        render.ReleaseBuffer(count, 0).map_err(|e| e.to_string())?;
        Ok(())
    };

    fill(frames)?;
    client.Start().map_err(|e| e.to_string())?;
    let mut drain = 0;
    let mut err = String::new();
    while !stop() {
        if WaitForSingleObject(event.0, 2000) != WAIT_OBJECT_0 {
            err = "Le peripherique audio ne repond plus".into();
            break;
        }
        if exclusive {
            if ended.get() {
                drain += 1;
                if drain > 2 {
                    break;
                }
            }
            fill(frames)?;
            continue;
        }
        let pad = match client.GetCurrentPadding() {
            Ok(p) => p,
            Err(_) => {
                err = "Peripherique de sortie perdu (debranche ?)".into();
                break;
            }
        };
        if ended.get() {
            if pad == 0 {
                break;
            }
            continue;
        }
        if frames > pad {
            fill(frames - pad)?;
        }
    }
    let _ = client.Stop();
    if err.is_empty() {
        Ok(())
    } else {
        Err(err)
    }
}
