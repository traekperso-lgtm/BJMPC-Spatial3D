//! Anneau SPSC lock-free pour capture → rendu. Capacité puissance de deux.

use std::sync::atomic::{AtomicUsize, Ordering};

pub struct SpscRing {
    buf: Vec<f32>,
    mask: usize,
    head: AtomicUsize,
    tail: AtomicUsize,
}

impl SpscRing {
    pub fn new(capacity: usize) -> Self {
        let mut n = 1usize;
        while n < capacity.max(2) {
            n <<= 1;
        }
        Self {
            buf: vec![0.0; n],
            mask: n - 1,
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    pub fn available(&self) -> usize {
        self.head.load(Ordering::Acquire) - self.tail.load(Ordering::Acquire)
    }

    pub fn push(&self, x: &[f32], channels: usize) -> usize {
        if channels == 0 {
            return 0;
        }
        let h = self.head.load(Ordering::Relaxed);
        let t = self.tail.load(Ordering::Acquire);
        let mut n = x.len().min(self.buf.len() - (h - t));
        n -= n % channels;
        let buf = self.buf.as_ptr() as *mut f32;
        for i in 0..n {
            unsafe {
                *buf.add((h + i) & self.mask) = x[i];
            }
        }
        self.head.store(h + n, Ordering::Release);
        n
    }

    pub fn pop(&self, dst: &mut [f32]) -> usize {
        let t = self.tail.load(Ordering::Relaxed);
        let h = self.head.load(Ordering::Acquire);
        let n = dst.len().min(h - t);
        for i in 0..n {
            dst[i] = self.buf[(t + i) & self.mask];
        }
        self.tail.store(t + n, Ordering::Release);
        n
    }
}

// Safety: SPSC — un producteur, un consommateur. Les indices atomiques sérialisent l’accès.
unsafe impl Sync for SpscRing {}
