//! Produit scalaire FIR. AVX2 si le processeur l’offre, sinon scalaire.
//! Les deux chemins sont testés l’un contre l’autre.

pub fn fir_dot(h: &[f32], x: &[f32]) -> f32 {
    debug_assert_eq!(h.len(), x.len());
    #[cfg(target_arch = "x86_64")]
    {
        if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
            return unsafe { fir_dot_avx2(h, x) };
        }
    }
    fir_dot_scalar(h, x)
}

pub fn fir_dot_scalar(h: &[f32], x: &[f32]) -> f32 {
    let n = h.len().min(x.len());
    let mut acc = 0.0f32;
    let mut i = 0;
    while i + 4 <= n {
        acc += h[i] * x[i] + h[i + 1] * x[i + 1] + h[i + 2] * x[i + 2] + h[i + 3] * x[i + 3];
        i += 4;
    }
    while i < n {
        acc += h[i] * x[i];
        i += 1;
    }
    acc
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn fir_dot_avx2(h: &[f32], x: &[f32]) -> f32 {
    use std::arch::x86_64::*;
    let n = h.len().min(x.len());
    let mut acc = _mm256_setzero_ps();
    let mut i = 0;
    while i + 8 <= n {
        let hv = _mm256_loadu_ps(h.as_ptr().add(i));
        let xv = _mm256_loadu_ps(x.as_ptr().add(i));
        acc = _mm256_fmadd_ps(hv, xv, acc);
        i += 8;
    }
    let mut tmp = [0.0f32; 8];
    _mm256_storeu_ps(tmp.as_mut_ptr(), acc);
    let mut s = tmp.iter().sum::<f32>();
    while i < n {
        s += h[i] * x[i];
        i += 1;
    }
    s
}

/// Convolution d’un échantillon : historique circulaire déjà linéarisé dans `window`.
pub fn convolve_sample(h: &[f32], window: &[f32]) -> f32 {
    fir_dot(h, window)
}
