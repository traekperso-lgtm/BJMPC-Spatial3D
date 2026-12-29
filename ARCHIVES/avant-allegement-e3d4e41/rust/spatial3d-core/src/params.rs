//! Passage de paramètres sans verrou : seqlock.
//! Le fil de contrôle écrit, le fil audio lit une copie. Aucun mutex.

use std::sync::atomic::{AtomicU32, Ordering};

pub const MAX_OBJECTS: usize = 16;

#[derive(Clone, Copy, Debug)]
pub struct ObjectPose {
    pub azimuth_deg: f32,
    pub elevation_deg: f32,
    pub distance_m: f32,
    pub gain: f32,
    pub mute: bool,
}

impl Default for ObjectPose {
    fn default() -> Self {
        Self {
            azimuth_deg: 0.0,
            elevation_deg: 0.0,
            distance_m: 1.5,
            gain: 1.0,
            mute: false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct EngineParams {
    pub objects: [ObjectPose; MAX_OBJECTS],
    pub object_count: u32,
    pub master_gain: f32,
    pub room: f32,
}

impl Default for EngineParams {
    fn default() -> Self {
        Self {
            objects: [ObjectPose::default(); MAX_OBJECTS],
            object_count: 0,
            master_gain: 1.0,
            room: 0.0,
        }
    }
}

/// Stockage atomique bit-à-bit des f32. Seqlock pair = stable.
pub struct ParamMailbox {
    seq: AtomicU32,
    bits: [AtomicU32; MAILBOX_WORDS],
}

const MAILBOX_WORDS: usize = 4 + MAX_OBJECTS * 5;

impl ParamMailbox {
    pub fn new() -> Self {
        let m = Self {
            seq: AtomicU32::new(0),
            bits: std::array::from_fn(|_| AtomicU32::new(0)),
        };
        m.publish(&EngineParams::default());
        m
    }

    pub fn publish(&self, p: &EngineParams) {
        let s = self.seq.load(Ordering::Relaxed);
        self.seq.store(s.wrapping_add(1), Ordering::Release);
        let mut i = 0;
        self.bits[i].store(p.object_count, Ordering::Relaxed);
        i += 1;
        self.bits[i].store(p.master_gain.to_bits(), Ordering::Relaxed);
        i += 1;
        self.bits[i].store(p.room.to_bits(), Ordering::Relaxed);
        i += 1;
        self.bits[i].store(0, Ordering::Relaxed);
        i += 1;
        for o in &p.objects {
            self.bits[i].store(o.azimuth_deg.to_bits(), Ordering::Relaxed);
            self.bits[i + 1].store(o.elevation_deg.to_bits(), Ordering::Relaxed);
            self.bits[i + 2].store(o.distance_m.to_bits(), Ordering::Relaxed);
            self.bits[i + 3].store(o.gain.to_bits(), Ordering::Relaxed);
            self.bits[i + 4].store(o.mute as u32, Ordering::Relaxed);
            i += 5;
        }
        self.seq.store(s.wrapping_add(2), Ordering::Release);
    }

    pub fn load(&self) -> EngineParams {
        loop {
            let s1 = self.seq.load(Ordering::Acquire);
            if s1 & 1 != 0 {
                continue;
            }
            let mut p = EngineParams::default();
            let mut i = 0;
            p.object_count = self.bits[i].load(Ordering::Relaxed);
            i += 1;
            p.master_gain = f32::from_bits(self.bits[i].load(Ordering::Relaxed));
            i += 1;
            p.room = f32::from_bits(self.bits[i].load(Ordering::Relaxed));
            i += 2;
            for o in &mut p.objects {
                o.azimuth_deg = f32::from_bits(self.bits[i].load(Ordering::Relaxed));
                o.elevation_deg = f32::from_bits(self.bits[i + 1].load(Ordering::Relaxed));
                o.distance_m = f32::from_bits(self.bits[i + 2].load(Ordering::Relaxed));
                o.gain = f32::from_bits(self.bits[i + 3].load(Ordering::Relaxed));
                o.mute = self.bits[i + 4].load(Ordering::Relaxed) != 0;
                i += 5;
            }
            let s2 = self.seq.load(Ordering::Acquire);
            if s1 == s2 {
                return p;
            }
        }
    }

    /// Lecture audio : si l’écrivain est en cours, on garde `fallback` (pas d’attente).
    pub fn try_load(&self, fallback: EngineParams) -> EngineParams {
        let s1 = self.seq.load(Ordering::Acquire);
        if s1 & 1 != 0 {
            return fallback;
        }
        let mut p = EngineParams::default();
        let mut i = 0;
        p.object_count = self.bits[i].load(Ordering::Relaxed);
        i += 1;
        p.master_gain = f32::from_bits(self.bits[i].load(Ordering::Relaxed));
        i += 1;
        p.room = f32::from_bits(self.bits[i].load(Ordering::Relaxed));
        i += 2;
        for o in &mut p.objects {
            o.azimuth_deg = f32::from_bits(self.bits[i].load(Ordering::Relaxed));
            o.elevation_deg = f32::from_bits(self.bits[i + 1].load(Ordering::Relaxed));
            o.distance_m = f32::from_bits(self.bits[i + 2].load(Ordering::Relaxed));
            o.gain = f32::from_bits(self.bits[i + 3].load(Ordering::Relaxed));
            o.mute = self.bits[i + 4].load(Ordering::Relaxed) != 0;
            i += 5;
        }
        let s2 = self.seq.load(Ordering::Acquire);
        if s1 == s2 {
            p
        } else {
            fallback
        }
    }
}

impl Default for ParamMailbox {
    fn default() -> Self {
        Self::new()
    }
}
