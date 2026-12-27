mod alsa;
mod wav;

use spatial3d_core::engine::{Engine, EngineConfig, OutputKind};
use spatial3d_core::layout::layout_from_name;
use spatial3d_core::params::ObjectPose;
use std::env;
use wav::{read_wav, write_wav_f32};

fn usage() {
    eprintln!(
        "spatial3d-cli-rs — cœur Spatial3D Rust
  spatial3d-cli-rs <in.wav> --wav <out.wav> [--sortie casque|5.1|7.1|7.1.4]
  spatial3d-cli-rs --live [--device hw:0,0] [--latence-us 2000]
  spatial3d-cli-rs --objet --az <deg> --el <deg> --dist <m> --wav out.wav   (entrée mono)

Azimut positif = gauche. Casque = binaural HRTF. Enceintes = VBAP."
    );
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--aide") {
        usage();
        std::process::exit(if args.is_empty() { 2 } else { 0 });
    }
    if let Err(e) = run(&args) {
        eprintln!("Erreur : {e}");
        std::process::exit(1);
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let mut input = None;
    let mut wav_out = None;
    let mut sortie = "casque".to_string();
    let mut live = false;
    let mut device = "default".to_string();
    let mut latency_us = 2000u32;
    let mut objet = false;
    let mut ambisonics = false;
    let mut az = 0.0f32;
    let mut el = 0.0f32;
    let mut dist = 1.5f32;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--wav" => {
                i += 1;
                wav_out = Some(args.get(i).ok_or("--wav demande un chemin")?.clone());
            }
            "--sortie" => {
                i += 1;
                sortie = args.get(i).ok_or("--sortie")?.clone();
            }
            "--live" => live = true,
            "--device" => {
                i += 1;
                device = args.get(i).ok_or("--device")?.clone();
            }
            "--latence-us" => {
                i += 1;
                latency_us = args.get(i).ok_or("--latence-us")?.parse().map_err(|_| "latence")?;
            }
            "--objet" => objet = true,
            "--ambisonique" | "--ambisonics" => ambisonics = true,
            "--az" => {
                i += 1;
                az = args.get(i).ok_or("--az")?.parse().map_err(|_| "az")?;
            }
            "--el" => {
                i += 1;
                el = args.get(i).ok_or("--el")?.parse().map_err(|_| "el")?;
            }
            "--dist" => {
                i += 1;
                dist = args.get(i).ok_or("--dist")?.parse().map_err(|_| "dist")?;
            }
            s if !s.starts_with('-') => input = Some(s.to_string()),
            other => return Err(format!("option inconnue {other}")),
        }
        i += 1;
    }

    if live {
        return run_live(&device, latency_us, &sortie);
    }
    let input = input.ok_or("fichier d’entrée manquant")?;
    let wav_out = wav_out.ok_or("--wav obligatoire hors Windows / sans --live")?;
    let wav = read_wav(&input)?;
    let layout = layout_from_name(&sortie).ok_or("disposition inconnue")?;
    let headphones = layout.headphones;
    let in_ch = wav.channels;
    let mut eng = Engine::new(EngineConfig {
        sample_rate: wav.sample_rate as f32,
        input_channels: in_ch,
        output: if headphones {
            OutputKind::Headphones
        } else {
            OutputKind::Speakers
        },
        layout: if headphones { None } else { Some(layout.clone()) },
        max_block: 128,
        ambisonics,
    })?;
    if objet {
        if in_ch != 1 {
            return Err("--objet attend un WAV mono".into());
        }
        eng.set_poses(&[ObjectPose {
            azimuth_deg: az,
            elevation_deg: el,
            distance_m: dist,
            gain: 1.0,
            mute: false,
        }]);
    }
    let frames = wav.samples.len() / in_ch;
    let out_ch = eng.output_channels();
    let mut output = vec![0.0f32; frames * out_ch];
    let block = 64usize;
    let mut f = 0;
    while f < frames {
        let n = (frames - f).min(block);
        eng.process(
            &wav.samples[f * in_ch..(f + n) * in_ch],
            &mut output[f * out_ch..(f + n) * out_ch],
            n,
        );
        f += n;
    }
    write_wav_f32(&wav_out, out_ch as u16, wav.sample_rate, &output)?;
    println!(
        "Rendu {} → {} ({} canaux, {} Hz, blocs de {block})",
        input, wav_out, out_ch, wav.sample_rate
    );
    Ok(())
}

fn run_live(device: &str, latency_us: u32, sortie: &str) -> Result<(), String> {
    let layout = layout_from_name(sortie).ok_or("disposition inconnue")?;
    if !layout.headphones {
        return Err("le mode --live de cette CLI est binaural (casque)".into());
    }
    let mut eng = Engine::new(EngineConfig {
        sample_rate: 48_000.0,
        input_channels: 2,
        output: OutputKind::Headphones,
        layout: None,
        max_block: 128,
        ambisonics: false,
    })?;
    // banc : sinus 440 Hz placé à gauche, pour vérifier le chemin ALSA si une carte existe
    let mut phase = 0.0f32;
    println!("ALSA {device}, latence demandée {latency_us} µs, blocs 64, float 32, soft_resample=0");
    alsa::play_f32(device, 2, 48_000, latency_us, |buf| {
        let frames = buf.len() / 2;
        let mut input = vec![0.0f32; frames * 2];
        for n in 0..frames {
            let s = (phase * 2.0 * std::f32::consts::PI).sin() * 0.1;
            phase = (phase + 440.0 / 48_000.0).fract();
            input[n * 2] = s;
            input[n * 2 + 1] = 0.0;
        }
        eng.process(&input, buf, frames);
        frames
    })
}
