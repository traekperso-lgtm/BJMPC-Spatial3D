# Spatial3D — cœur Rust

Réécriture du **cœur temps réel** de spatialisation. L’application Windows (`Spatial3D.exe`)
et `spatial3d-cli` appellent ce crate pour le rendu normal. Un fichier SOFA, l’effet 8D et
l’étalement restent sur le moteur C++, qui les possède déjà.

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
- WASAPI : la chaîne Windows (`spatial3d-wasapi`) ouvre le pilote en Rust, y compris lecture exclusive, IAudioClient3, capture, volume et mode sans VB-Cable. Non mesurable sur cette VM Linux.

## Mesures sur la VM (rendu CLI, pas une écoute)

Bruit, 48 kHz, casque :

- az 90° : ILD 14,45 dB, ITD 37 échantillons
- face : ILD 0 dB, ITD 0
- az −90° : ILD −14,45 dB, ITD −37
- 0,6 m vs 6 m (az 30°) : rapport d’énergie ≈ 31,6
- FOA AmbiX depuis la gauche : ILD 7,35 dB
