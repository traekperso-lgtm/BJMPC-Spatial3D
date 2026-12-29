# Archives Spatial3D

`avant-allegement-e3d4e41/` est la copie complète du dépôt au commit `e3d4e41`
(après le chemin direct Rust, avant l’allègement).

Elle conserve l’ancien moteur C++ en double : VBAP, convolution HRTF, HRTF intégrée
C++, étalement MDAP, fichier SOFA, et le rendu binaural de repli.

La version active ne garde qu’un moteur de spatialisation, le crate Rust.
L’hôte Windows (interface) reste en C++ et appelle la chaîne WASAPI en Rust.
Le temps réel de la version active capture les autres applications, sans câble virtuel.

`hote-cpp-5f0fee1/` conserve l’ancien hôte C++ du moteur temps réel
(`engine.cpp`, `renderer.cpp`, `dsp.cpp`, `live_core.cpp`) tel qu’il était
au commit `5f0fee1`. Le traitement actif est `rust/spatial3d-engine`.
L’interface graphique n’a pas été archivée.
