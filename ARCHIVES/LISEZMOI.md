# Archives Spatial3D

`avant-allegement-e3d4e41/` est la copie complète du dépôt au commit `e3d4e41`
(après le chemin direct Rust, avant l’allègement).

Elle conserve l’ancien moteur C++ en double : VBAP, convolution HRTF, HRTF intégrée
C++, étalement MDAP, fichier SOFA, et le rendu binaural de repli.

La version active ne garde qu’un moteur de spatialisation, le crate Rust.
L’hôte Windows (interface) reste en C++ et appelle la chaîne WASAPI en Rust.
Le temps réel de la version active capture les autres applications, sans câble virtuel.
