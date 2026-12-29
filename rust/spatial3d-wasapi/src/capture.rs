//! Capture WASAPI partagée, au format de mixage du périphérique.

use crate::com::{default_mask, open_device, ComGuard, Event, Mmcss};
use windows::core::Interface;
use windows::Win32::Media::Audio::{
    IAudioCaptureClient, IAudioClient, IAudioClient3, AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    WAVEFORMATEXTENSIBLE,
};
use windows::Win32::Media::KernelStreaming::KSDATAFORMAT_SUBTYPE_PCM;
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::{CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::Threading::WaitForSingleObject;

pub struct Capture {
    _com: ComGuard,
    client: IAudioClient,
    capture: IAudioCaptureClient,
    event: Event,
    pub channels: i32,
    pub rate: i32,
    pub mask: u32,
    bits: u16,
    float: bool,
    pub period_ms: f64,
    pub mode: String,
    conv: Vec<f32>,
}

fn init_low_latency(client: &IAudioClient, format: *const windows::Win32::Media::Audio::WAVEFORMATEX) -> Option<u32> {
    let client3 = client.cast::<IAudioClient3>().ok()?;
    let mut def = 0;
    let mut fund = 0;
    let mut min = 0;
    let mut max = 0;
    unsafe {
        if client3
            .GetSharedModeEnginePeriod(format, &mut def, &mut fund, &mut min, &mut max)
            .is_err()
            || min == 0
            || min >= def
        {
            return None;
        }
        if client3
            .InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, min, format, None)
            .is_err()
        {
            return None;
        }
    }
    Some(min)
}

impl Capture {
    pub fn open(id: &str, buffer_ms: i32, low_latency: bool) -> Result<Self, String> {
        let com = ComGuard::new();
        unsafe { Self::open_inner(com, id, buffer_ms, low_latency) }
    }

    unsafe fn open_inner(com: ComGuard, id: &str, buffer_ms: i32, low_latency: bool) -> Result<Self, String> {
        let device = open_device(id, true).map_err(|e| crate::com::hr_text("Peripherique de capture introuvable", e))?;
        let mut client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| crate::com::hr_text("Activation de la capture impossible", e))?;
        let mix = client
            .GetMixFormat()
            .map_err(|e| crate::com::hr_text("Format de capture illisible", e))?;
        if mix.is_null() {
            return Err("Format de capture illisible".into());
        }
        let channels = (*mix).nChannels as i32;
        let rate = (*mix).nSamplesPerSec as i32;
        let mut bits = (*mix).wBitsPerSample;
        let mut float = (*mix).wFormatTag == 3;
        let mut mask = 0u32;
        if (*mix).wFormatTag == 0xFFFE && (*mix).cbSize >= 22 {
            let ext = mix as *const WAVEFORMATEXTENSIBLE;
            mask = std::ptr::addr_of!((*ext).dwChannelMask).read_unaligned();
            let sub = std::ptr::addr_of!((*ext).SubFormat).read_unaligned();
            float = sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
            if !float && sub != KSDATAFORMAT_SUBTYPE_PCM {
                float = false;
            }
            bits = (*mix).wBitsPerSample;
        }
        if mask == 0 {
            mask = default_mask(channels);
        }

        let mut period = None;
        if low_latency {
            period = init_low_latency(&client, mix);
            if period.is_none() {
                client = device
                    .Activate(CLSCTX_ALL, None)
                    .map_err(|e| crate::com::hr_text("Activation de la capture impossible", e))?;
            }
        }
        if period.is_none() {
            let hr = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                buffer_ms as i64 * 10_000,
                0,
                mix,
                None,
            );
            CoTaskMemFree(Some(mix as *const _));
            hr.map_err(|e| crate::com::hr_text("Initialisation de la capture refusee", e))?;
        } else {
            CoTaskMemFree(Some(mix as *const _));
        }

        let (period_ms, mode) = if let Some(frames) = period {
            (1000.0 * frames as f64 / rate as f64, "faible latence (IAudioClient3)".into())
        } else {
            let mut def = 0i64;
            let mut min = 0i64;
            let _ = client.GetDevicePeriod(Some(&mut def), Some(&mut min));
            (if def > 0 { def as f64 / 10_000.0 } else { 10.0 }, "standard".into())
        };

        let event = Event::auto()?;
        client.SetEventHandle(event.0).map_err(|e| e.to_string())?;
        let capture: IAudioCaptureClient = client
            .GetService()
            .map_err(|e| crate::com::hr_text("Service de capture indisponible", e))?;
        Ok(Self {
            _com: com,
            client,
            capture,
            event,
            channels,
            rate,
            mask,
            bits,
            float,
            period_ms,
            mode,
            conv: Vec::new(),
        })
    }

    pub fn run<F, S>(&mut self, mut sink: F, stop: S) -> Result<(), String>
    where
        F: FnMut(&[f32], bool, bool),
        S: Fn() -> bool,
    {
        let _com = ComGuard::new();
        let _mmcss = Mmcss::pro_audio();
        unsafe {
            self.client
                .Start()
                .map_err(|_| "Demarrage de la capture impossible".to_string())?;
            let mut err = String::new();
            while !stop() {
                let _ = WaitForSingleObject(self.event.0, 200);
                let mut packet = match self.capture.GetNextPacketSize() {
                    Ok(n) => n,
                    Err(_) => {
                        err = "Peripherique de capture perdu".into();
                        break;
                    }
                };
                while packet > 0 {
                    let mut data = std::ptr::null_mut();
                    let mut frames = 0u32;
                    let mut flags = 0u32;
                    if self
                        .capture
                        .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                        .is_err()
                    {
                        break;
                    }
                    let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                    let samples = frames as usize * self.channels as usize;
                    self.conv.resize(samples, 0.0);
                    if silent || data.is_null() {
                        self.conv.fill(0.0);
                    } else if self.float && self.bits == 32 {
                        std::ptr::copy_nonoverlapping(data as *const f32, self.conv.as_mut_ptr(), samples);
                    } else {
                        let bytes = (self.bits / 8) as usize;
                        for i in 0..samples {
                            let src = data.add(i * bytes);
                            let v = if bytes == 2 {
                                i16::from_le_bytes([*src, *src.add(1)]) as i32 * 65536
                            } else if bytes == 3 {
                                i32::from_le_bytes([0, *src, *src.add(1), *src.add(2)])
                            } else if bytes == 4 {
                                i32::from_le_bytes([*src, *src.add(1), *src.add(2), *src.add(3)])
                            } else {
                                0
                            };
                            self.conv[i] = v as f32 / 2_147_483_648.0;
                        }
                    }
                    sink(
                        &self.conv,
                        silent,
                        flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0,
                    );
                    let _ = self.capture.ReleaseBuffer(frames);
                    packet = match self.capture.GetNextPacketSize() {
                        Ok(n) => n,
                        Err(_) => break,
                    };
                }
            }
            let _ = self.client.Stop();
            if err.is_empty() {
                Ok(())
            } else {
                Err(err)
            }
        }
    }
}
