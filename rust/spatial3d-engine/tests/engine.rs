use spatial3d_core::layout::layout_from_name;
use spatial3d_engine::dsp::{distance_alignment, DistanceAligner, Limiter};
use spatial3d_engine::gain::{capture_gain, raw_peak_unattenuated, HUSH_SCALE};
use spatial3d_engine::render::{RenderOptions, Renderer, Source};
use spatial3d_engine::resample::{AdaptiveResampler, DriftController};

fn stereo_sources() -> Vec<Source> {
    vec![
        Source { az: 30.0, el: 0.0, dist: 2.5, lfe: false, weights: vec![1.0, 0.0], label: "G".into() },
        Source { az: -30.0, el: 0.0, dist: 2.5, lfe: false, weights: vec![0.0, 1.0], label: "D".into() },
    ]
}

#[test]
fn distance_par_defaut_ne_baisse_pas_le_niveau() {
    let layout = layout_from_name("2.0").unwrap();
    let mut r = Renderer::new(stereo_sources(), 2, layout, 48000.0, RenderOptions::default()).unwrap();
    let frames = 2048;
    let mut input = vec![0.0f32; frames * 2];
    for n in 0..frames {
        let s = (n as f32 * 0.07).sin() * 0.25;
        input[n * 2] = s;
        input[n * 2 + 1] = s;
    }
    let mut out = vec![0.0f32; frames * 2];
    r.process(&input, &mut out, frames);
    let mut peak_in = 0.0f32;
    let mut peak_out = 0.0f32;
    for n in 512..frames {
        peak_in = peak_in.max(input[n * 2].abs());
        peak_out = peak_out.max(out[n * 2].abs()).max(out[n * 2 + 1].abs());
    }
    let ratio = peak_out / peak_in.max(1e-6);
    assert!(ratio > 0.85 && ratio < 1.15, "niveau stereo a 2,5 m : {ratio}");
}

#[test]
fn compensation_suit_la_baisse_lue() {
    assert!((capture_gain(HUSH_SCALE) - 1.0 / HUSH_SCALE).abs() < 1.0);
    assert_eq!(capture_gain(1.0), 1.0);
    assert_eq!(capture_gain(0.8), 1.0);
    assert!(raw_peak_unattenuated(0.2));
    assert!(!raw_peak_unattenuated(0.0001));
}

#[test]
fn limiteur_sous_le_seuil() {
    let mut lim = Limiter::new(48000.0, 2, 0.97, 120.0, 1.5);
    let mut x = vec![0.0f32; 4800 * 2];
    for n in 0..4800 {
        x[n * 2] = 2.0;
        x[n * 2 + 1] = -2.0;
    }
    lim.process(&mut x, 4800);
    let peak = x.iter().fold(0.0f32, |a, v| a.max(v.abs()));
    assert!(peak <= 0.9701, "crete {peak}");
}

#[test]
fn alignement_retard_et_niveau() {
    let mut a = DistanceAligner::new(2, 48000.0, 0.02);
    a.set_targets(&[0.001, 0.0], &[0.5, 1.0]);
    let mut warm = vec![0.0f32; 4800 * 2];
    a.process(&mut warm, 4800);
    let mut y = vec![0.0f32; 4800 * 2];
    y[1000 * 2] = 1.0;
    y[1000 * 2 + 1] = 1.0;
    a.process(&mut y, 4800);
    assert!((y[1048 * 2] - 0.5).abs() < 1e-5);
    assert!((y[1000 * 2 + 1] - 1.0).abs() < 1e-5);
}

#[test]
fn reechantillonneur_gain_unitaire() {
    let mut rs = AdaptiveResampler::new(1);
    rs.set_nominal_ratio(1.0);
    let mut x = vec![0.0f32; 8000];
    for n in 0..x.len() {
        x[n] = (n as f32 * 0.1).sin() * 0.5;
    }
    rs.push(&x);
    let mut y = vec![0.0f32; 4000];
    let got = rs.pull(&mut y, 4000, 1.0);
    assert!(got > 1000);
    let peak = y[500..got].iter().fold(0.0f32, |a, v| a.max(v.abs()));
    assert!((peak - 0.5).abs() < 0.02, "crete {peak}");
}

#[test]
fn marge_ne_descend_pas_sous_le_plancher() {
    let dc = DriftController::new(48000.0, 48000.0, 5.0, 200.0);
    assert!((dc.margin_ms() - DriftController::FLOOR_MS).abs() < 0.01);
    let (delay, gain) = distance_alignment(&[2.5, 2.5], false);
    assert_eq!(delay, vec![0.0, 0.0]);
    assert_eq!(gain, vec![1.0, 1.0]);
}
