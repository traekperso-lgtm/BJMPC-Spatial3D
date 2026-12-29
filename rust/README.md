# Spatial3D — cœur Rust

Réécriture du **cœur temps réel** de spatialisation. L’application Windows (`Spatial3D.exe`)
et `spatial3d-cli` appellent ce crate pour tout le rendu. L’ancien moteur C++ (SOFA,
étalement, convolution) est dans `ARCHIVES/`. L’effet 8D tourne les poses du crate.

## Chemin direct (source binaire)

La CLI Rust lit le WAV tel quel (`spatial3d-core::decode`) : format, fréquence et masque
de canaux d’origine. Les échantillons ne sont pas rééchantillonnés. Une seule conversion
vers f32 alimente le moteur, par blocs, sans copie flottante du fichier entier.

Formats gérés : PCM 8/16/24/32 bits, IEEE float 32/64 bits, `WAVE_FORMAT_EXTENSIBLE`.
Refusés (pas de transcodage) : compressé, A-law, µ-law, RF64, AIFF, FLAC.

`--copie-native` réécrit la source dans son format. `--conserver-pcm` quantifie une seule
fois le rendu spatialisé vers le PCM d’entrée. Sinon la sortie est un WAV float 32 à la
fréquence native (le DSP est f32). Si la source n’est pas à 48 kHz, seules les réponses
HRTF KEMAR sont rééchantillonnées.

L’interface Windows reste l’hôte graphique ; elle n’a pas été réécrite.
Le temps réel (capture, compensation, dérive, rendu, pièce, limiteur) est `spatial3d-engine`,
qui appelle `spatial3d-core` directement. WASAPI reste `spatial3d-wasapi`.

## Ce que fait le moteur

- Traitement **f32**, blocs jusqu’à 256 trames (la CLI utilise 64).
- `Engine::process` : pas d’allocation, pas de verrou, pas d’appel système. Les poses passent par
  un seqlock (`ParamMailbox`).
- **Casque** : HRTF MIT KEMAR (710 directions, même fichier `res/hrtf_kemar_48k.bin`), interpolation
  barycentrique, convolution FIR directe (latence algorithmique nulle côté bloc).
- **Enceintes** : VBAP 2D/3D, y compris hauteurs 7.1.4.
- **Objets libres** : azimut, élévation, distance.
- **Ambisonique** AmbiX ordre 1–2, décodage vers 12 directions puis HRTF ou VBAP.
- Distance : gain 1/r, absorption de l’air (passe-bas), champ proche (ITD/ILD renforcés sous ~1,2 m).
- SIMD : produit FIR AVX2+FMA si disponible, sinon scalaire ; les deux chemins sont testés.

Ce n’est **pas** une revendication de supériorité mesurée sur EAX, Atmos ou Windows Sonic.

## Ce qu’il faudrait pour viser le niveau d’un renderer d’objets commercial

- HRTF individualisée ou large base (pas seulement KEMAR à une distance) ;
- suivi de tête ;
- modèle de pièce géométrique ou mesuré, occlusion, diffraction ;
- métadonnées d’objets (Atmos/DTS:X), inaccessibles sans licence ;
- écoutes et mesures binaurales / haut-parleurs. Rien de cela n’est disponible sur la VM d’intégration.

## Compiler et tester

```
cd rust
cargo test --workspace --release
cargo build --release -p spatial3d-cli
./target/release/spatial3d-cli entree.wav --wav sortie.wav --sortie casque
./target/release/spatial3d-cli entree.wav --wav stereo.wav --sortie stereo
./target/release/spatial3d-cli entree.wav --wav libre.wav --enceintes "0,0;120,0;-120,30"
./target/release/spatial3d-cli entree.wav --copie-native copie.wav
./target/release/spatial3d-cli mono.wav --wav gauche.wav --sortie casque --objet --az 90 --el 0 --dist 1.5
```

`--live` ouvre ALSA (`hw:` de préférence, float 32, `soft_resample=0`, latence demandée 2 ms).
`libasound` est chargé à l’exécution, pour que le workspace se compile sans la bibliothèque.
Une VM sans `/dev/snd` ne peut pas prouver la latence périphérique ni l’écoute.

## Latence

- Cœur : convolution FIR directe, 0 échantillon de retard de bloc. Le FIR KEMAR a son propre
  onset (la mesure).
- CLI hors ligne : blocs de 64 (1,33 ms à 48 kHz), sans périphérique.
- ALSA : période demandée via `snd_pcm_set_params`. Non mesurable ici.
- WASAPI : crate `spatial3d-wasapi` (lecture, capture des autres applications, volume). Non mesurable sur une VM sans carte son.

## Mesures sur la VM (rendu CLI, pas une écoute)

Bruit, 48 kHz, casque :

- az 90° : ILD 14,45 dB, ITD 37 échantillons
- face : ILD 0 dB, ITD 0
- az −90° : ILD −14,45 dB, ITD −37
- 0,6 m vs 6 m (az 30°) : rapport d’énergie ≈ 31,6
- FOA AmbiX depuis la gauche : ILD 7,35 dB
