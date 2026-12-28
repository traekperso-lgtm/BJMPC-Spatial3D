mod alsa;

use spatial3d_core::decode::{decode_wav_file, HANDLED_FORMATS};
use spatial3d_core::direct::{spatialize, write_native, write_render, DirectOptions, DirectSink};
use spatial3d_core::engine::{Engine, EngineConfig, OutputKind};
use spatial3d_core::layout::{layout_from_name, layout_from_speakers};
use spatial3d_core::params::ObjectPose;
use std::env;

fn usage() {
    eprintln!(
        "spatial3d-cli-rs — chemin direct Spatial3D
  spatial3d-cli-rs <in.wav> --wav <out.wav> [--sortie casque|stereo|5.1|7.1|7.1.4]
  spatial3d-cli-rs <in.wav> --wav <out.wav> --enceintes az,el;az,el;...
  spatial3d-cli-rs <in.wav> --copie-native <out.wav>
  spatial3d-cli-rs <in.wav> --info
  spatial3d-cli-rs --formats
  spatial3d-cli-rs --live [--device hw:0,0] [--latence-us 2000]
  spatial3d-cli-rs --objet --az <deg> --el <deg> --dist <m> --wav out.wav   (entrée mono)

Le WAV est lu dans son format natif. La fréquence source est conservée.
Casque = HRTF KEMAR. Enceintes = VBAP 2D/3D. Azimut positif = gauche.

Formats : {HANDLED_FORMATS}"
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

fn parse_speakers(spec: &str) -> Result<Vec<(f32, f32)>, String> {
    let mut out = Vec::new();
    for part in spec.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let mut it = part.split(',');
        let az: f32 = it
            .next()
            .ok_or("enceinte az,el")?
            .trim()
            .parse()
            .map_err(|_| "azimut d’enceinte")?;
        let el: f32 = it
            .next()
            .ok_or("enceinte az,el")?
            .trim()
            .parse()
            .map_err(|_| "élévation d’enceinte")?;
        out.push((az, el));
    }
    if out.is_empty() {
        return Err("--enceintes vide".into());
    }
    Ok(out)
}

fn run(args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| a == "--formats") {
        println!("{HANDLED_FORMATS}");
        return Ok(());
    }
    let mut input = None;
    let mut wav_out = None;
    let mut native_out = None;
    let mut sortie = "casque".to_string();
    let mut speakers_spec = None;
    let mut live = false;
    let mut device = "default".to_string();
    let mut latency_us = 2000u32;
    let mut objet = false;
    let mut ambisonics = false;
    let mut info = false;
    let mut keep_pcm = false;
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
            "--copie-native" => {
                i += 1;
                native_out = Some(args.get(i).ok_or("--copie-native")?.clone());
            }
            "--sortie" => {
                i += 1;
                sortie = args.get(i).ok_or("--sortie")?.clone();
            }
            "--enceintes" => {
                i += 1;
                speakers_spec = Some(args.get(i).ok_or("--enceintes")?.clone());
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
            "--info" => info = true,
            "--conserver-pcm" => keep_pcm = true,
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
    let native = decode_wav_file(&input)?;
    if info {
        println!("{}", native.describe());
        println!("{HANDLED_FORMATS}");
        return Ok(());
    }
    if let Some(path) = native_out {
        write_native(&path, &native)?;
        println!(
            "Copie native {} → {} ({})",
            input,
            path,
            native.describe()
        );
        return Ok(());
    }
    let wav_out = wav_out.ok_or("--wav obligatoire hors --live / --info / --copie-native")?;
    let sink = if let Some(spec) = speakers_spec {
        DirectSink::Speakers(layout_from_speakers("libre", &parse_speakers(&spec)?)?)
    } else {
        DirectSink::from_name(&sortie)?
    };
    let mut poses = None;
    if objet {
        if native.channels != 1 {
            return Err("--objet attend un WAV mono".into());
        }
        poses = Some(vec![ObjectPose {
            azimuth_deg: az,
            elevation_deg: el,
            distance_m: dist,
            gain: 1.0,
            mute: false,
        }]);
    }
    let render = spatialize(
        &native,
        &DirectOptions {
            sink,
            poses,
            ambisonics,
            limiter: true,
            block: 64,
        },
    )?;
    write_render(&wav_out, &render, keep_pcm)?;
    println!(
        "Direct {} → {} ({} → {} canaux, {} Hz, {})",
        input,
        wav_out,
        native.channels,
        render.channels,
        render.sample_rate,
        native.format.name()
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
