//! Baisse le volume de session des autres applications, puis le rétablit.

use crate::com::{utf16_to_string, ComGuard};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use windows::core::Interface;
use windows::Win32::Media::Audio::{
    eRender, IAudioSessionControl2, IAudioSessionManager2, ISimpleAudioVolume, IMMDeviceEnumerator,
    MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::Threading::GetCurrentProcessId;

pub const HUSH_SCALE: f32 = 1.0e-4;
const EVENT_CONTEXT: windows::core::GUID = windows::core::GUID::from_u128(0x6E3D1C40_8A21_4B77_9C14_537061746933);

#[derive(Clone)]
struct Saved {
    instance: String,
    pid: u32,
    volume: f32,
    mute: bool,
}

fn for_each_session(mut visit: impl FnMut(&IAudioSessionControl2)) {
    unsafe {
        let Ok(enumerator) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else {
            return;
        };
        let Ok(collection) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return;
        };
        let Ok(count) = collection.GetCount() else {
            return;
        };
        for i in 0..count {
            let Ok(device) = collection.Item(i) else { continue };
            let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                continue;
            };
            let Ok(sessions) = manager.GetSessionEnumerator() else { continue };
            let Ok(n) = sessions.GetCount() else { continue };
            for k in 0..n {
                let Ok(control) = sessions.GetSession(k) else { continue };
                let Ok(control2) = control.cast::<IAudioSessionControl2>() else { continue };
                visit(&control2);
            }
        }
    }
}

fn identity(control: &IAudioSessionControl2) -> Option<(String, u32)> {
    unsafe {
        let pid = control.GetProcessId().unwrap_or(0);
        let id = control.GetSessionInstanceIdentifier().ok()?;
        let instance = utf16_to_string(id.0);
        CoTaskMemFree(Some(id.0 as *const _));
        if instance.is_empty() {
            None
        } else {
            Some((instance, pid))
        }
    }
}

fn write_journal(path: &str, rows: &[Saved]) {
    let mut text = String::new();
    for row in rows {
        text.push_str(&format!(
            "{} {:.8} {} {}\n",
            row.pid,
            row.volume,
            if row.mute { 1 } else { 0 },
            row.instance
        ));
    }
    let _ = std::fs::write(path, text);
}

fn read_journal(path: &str) -> Vec<Saved> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for line in text.lines() {
        let mut parts = line.splitn(4, ' ');
        let Some(pid) = parts.next().and_then(|s| s.parse().ok()) else { continue };
        let Some(volume) = parts.next().and_then(|s| s.parse().ok()) else { continue };
        let Some(mute) = parts.next().and_then(|s| s.parse::<i32>().ok()) else { continue };
        let Some(instance) = parts.next() else { continue };
        rows.push(Saved {
            instance: instance.to_string(),
            pid,
            volume,
            mute: mute != 0,
        });
    }
    rows
}

pub fn restore(path: &str) {
    let rows = read_journal(path);
    if rows.is_empty() {
        let _ = std::fs::remove_file(path);
        return;
    }
    let _com = ComGuard::new();
    for_each_session(|control| {
        let Some((instance, pid)) = identity(control) else { return };
        let hit = rows
            .iter()
            .find(|row| !row.instance.is_empty() && row.instance == instance)
            .or_else(|| rows.iter().find(|row| row.pid != 0 && row.pid == pid));
        let Some(hit) = hit else { return };
        let Ok(volume) = control.cast::<ISimpleAudioVolume>() else { return };
        unsafe {
            let _ = volume.SetMasterVolume(hit.volume.clamp(0.0, 1.0), &EVENT_CONTEXT);
            let _ = volume.SetMute(hit.mute, &EVENT_CONTEXT);
        }
    });
    let _ = std::fs::remove_file(path);
}

struct State {
    journal: String,
    saved: Mutex<HashMap<String, Saved>>,
    gain_bits: AtomicU32,
    stop: AtomicBool,
    /// Capture déjà à plein niveau : la compensation ne doit plus remonter.
    unity: AtomicBool,
}

impl State {
    fn gain(&self) -> f32 {
        f32::from_bits(self.gain_bits.load(Ordering::Relaxed))
    }

    fn set_gain(&self, gain: f32) {
        self.gain_bits.store(gain.to_bits(), Ordering::Relaxed);
    }
}

fn hush_once(state: &State) {
    let self_pid = unsafe { GetCurrentProcessId() };
    let mut ratios: Vec<f32> = Vec::new();
    for_each_session(|control| {
        let Some((instance, pid)) = identity(control) else { return };
        if pid == self_pid {
            return;
        }
        let Ok(volume) = control.cast::<ISimpleAudioVolume>() else { return };
        let current = unsafe { volume.GetMasterVolume().unwrap_or(1.0) };
        let mute = unsafe { volume.GetMute().map(|m| m.as_bool()).unwrap_or(false) };
        let mut saved = state.saved.lock().unwrap();
        let entry = saved.entry(instance.clone()).or_insert_with(|| Saved {
            instance: instance.clone(),
            pid,
            volume: current,
            mute,
        });
        if !mute && (current - entry.volume * HUSH_SCALE).abs() > 1e-6 && current > HUSH_SCALE * 0.5 {
            entry.volume = current.clamp(0.0, 1.0);
            entry.mute = false;
        }
        if mute && entry.mute {
            return;
        }
        if mute && !entry.mute {
            entry.mute = true;
            return;
        }
        entry.mute = false;
        let target = (entry.volume * HUSH_SCALE).clamp(0.0, 1.0);
        unsafe {
            if (current - target).abs() > 1e-7 {
                let _ = volume.SetMasterVolume(target, &EVENT_CONTEXT);
            }
            if mute {
                let _ = volume.SetMute(false, &EVENT_CONTEXT);
            }
        }
        let applied = unsafe { volume.GetMasterVolume().unwrap_or(current) };
        if entry.volume > 1e-6 {
            ratios.push((applied / entry.volume).clamp(0.0, 1.0));
        }
    });
    let snapshot: Vec<Saved> = state.saved.lock().unwrap().values().cloned().collect();
    write_journal(&state.journal, &snapshot);
    if state.unity.load(Ordering::Relaxed) {
        state.set_gain(1.0);
    } else {
        state.set_gain(compensation_gain(&ratios));
    }
}

/// Compensation = 1 / baisse réellement lue. Si une session n’a pas baissé,
/// on ne multiplie pas : le mélange capturé contient encore ce son à plein niveau.
fn compensation_gain(ratios: &[f32]) -> f32 {
    if ratios.is_empty() {
        return 1.0;
    }
    let mut worst = 0.0f32;
    for &ratio in ratios {
        if ratio > 0.5 {
            return 1.0;
        }
        worst = worst.max(ratio);
    }
    if worst <= 1e-6 {
        1.0 / HUSH_SCALE
    } else {
        (1.0 / worst).clamp(1.0, 1.0 / HUSH_SCALE)
    }
}

pub struct Hush {
    state: Arc<State>,
    watcher: Option<JoinHandle<()>>,
}

impl Hush {
    pub fn new() -> Self {
        Self {
            state: Arc::new(State {
                journal: String::new(),
                saved: Mutex::new(HashMap::new()),
                gain_bits: AtomicU32::new(1.0f32.to_bits()),
                stop: AtomicBool::new(false),
                unity: AtomicBool::new(false),
            }),
            watcher: None,
        }
    }

    pub fn gain(&self) -> f32 {
        self.state.gain()
    }

    /// Si la capture n’est pas au niveau baissé, la compensation ferait saturer le limiteur.
    /// Un pic brut au-dessus de 0,01 ne peut pas venir d’un signal déjà multiplié par 1e-4.
    pub fn note_raw_peak(&self, peak: f32) {
        if peak > 0.01 && self.state.gain() > 2.0 {
            self.state.unity.store(true, Ordering::Relaxed);
            self.state.set_gain(1.0);
        }
    }

    pub fn start(&mut self, journal: &str) -> Result<(), String> {
        self.stop();
        let state = Arc::new(State {
            journal: journal.to_string(),
            saved: Mutex::new(HashMap::new()),
            gain_bits: AtomicU32::new(1.0f32.to_bits()),
            stop: AtomicBool::new(false),
            unity: AtomicBool::new(false),
        });
        let com = ComGuard::new();
        if !com.ok() {
            return Err("COM indisponible pour baisser le son direct".into());
        }
        hush_once(&state);
        let worker = state.clone();
        let watcher = std::thread::spawn(move || {
            let _com = ComGuard::new();
            while !worker.stop.load(Ordering::Relaxed) {
                hush_once(&worker);
                for _ in 0..5 {
                    if worker.stop.load(Ordering::Relaxed) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        });
        self.state = state;
        self.watcher = Some(watcher);
        Ok(())
    }

    pub fn stop(&mut self) {
        self.state.stop.store(true, Ordering::Relaxed);
        if let Some(watcher) = self.watcher.take() {
            let _ = watcher.join();
        }
        if !self.state.journal.is_empty() {
            restore(&self.state.journal);
        }
        self.state.saved.lock().unwrap().clear();
        self.state.set_gain(1.0);
    }
}

impl Drop for Hush {
    fn drop(&mut self) {
        self.stop();
    }
}
