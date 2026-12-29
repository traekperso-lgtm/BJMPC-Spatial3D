//! Compensation du volume de session baissé avant la capture.

pub const HUSH_SCALE: f32 = 1.0e-4;

/// Gain à appliquer à la capture.
/// `readback_ratio` est le volume lu après la baisse, divisé par le volume d’origine.
/// Au-dessus de 0,5, la session n’a pas vraiment baissé : on ne multiplie pas.
pub fn capture_gain(readback_ratio: f32) -> f32 {
    if !readback_ratio.is_finite() || readback_ratio > 0.5 {
        return 1.0;
    }
    if readback_ratio <= 1e-6 {
        return 1.0 / HUSH_SCALE;
    }
    (1.0 / readback_ratio).clamp(1.0, 1.0 / HUSH_SCALE)
}

/// Un pic brut déjà audible ne peut pas être un signal multiplié par 1e-4.
pub fn raw_peak_unattenuated(peak: f32) -> bool {
    peak > 0.01
}
