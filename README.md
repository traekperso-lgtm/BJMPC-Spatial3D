# Spatial3D — spatialisation 3D pour Windows

**BJMPC Informatique** · v0.10.0 · Windows

Spatial3D regarde comment le PC est équipé (casque, stéréo, 5.1, 7.1, 7.1.4…) et place le son au
meilleur endroit possible sur **ce** matériel. Le moteur temps réel, la spatialisation et la chaîne
WASAPI sont en Rust. L’interface Windows existante reste l’hôte. Aucun câble virtuel n’est demandé.

## L'application

Lancez **Spatial3D** (Bureau ou menu Démarrer). **Une seule fenêtre**, sans onglets :

- **À gauche** : le bouton « Activer le son 3D » (Spatial3D capture le son des autres applications
  et le rejoue spatialisé), la sortie audio et la disposition (automatique, casque, 5.1…), un état condensé
  (latence, volume, coupures, mode WASAPI — le détail dans les infobulles) et des **Options**
  repliées : WASAPI (latence minimale, sortie exclusive), démarrage.
- **À droite** : la **scène** vue de dessus, à l'échelle (anneaux de 1 à 4 m), avec les VU-mètres.
  - **Enceintes** : glissez-en une en **angle et en distance** pour la placer comme dans votre
    pièce ; les distances sont **compensées comme sur un ampli home-cinéma** (retard + niveau).
  - **Casque** : glissez les **haut-parleurs virtuels** (AVG, C, AVD, côtés, arrières) autour de
    vous, en angle et en distance : plus loin = plus faible et plus de pièce, plus près = plus
    présent. Le moteur binaural est reconstruit et échangé en direct, amorcé sur les dernières
    millisecondes de son et en fondu enchaîné : aucun trou, aucun clic.
  - **Hauteur au casque** — clic droit sur une source pour choisir de −30° à +75°.
    Coupez l’effet 8D. Le réglage déplace le canal complet, sans décoder les objets Atmos.
    La hauteur native est conservée à défaut de réglage. Le caisson reste inchangé.
  - Positions mémorisées ; double-clic ou « Positions d'origine » pour revenir aux angles ITU à 2,5 m.
  - **Effet 8D** (casque, case à cocher, désactivé par défaut) : toute la scène tourne lentement autour
    de la tête, un tour en 10 secondes, comme les morceaux « 8D ». Les sources glissent sur une couronne
    de 24 haut-parleurs virtuels (HRTF et pièce comprises) avec des gains qui évoluent à chaque
    échantillon : ni clic ni trou de niveau (le son reste naturellement plus faible derrière, comme
    avec une vraie tête). C'est un effet pour la musique : il remplace le placement d'origine, à
    désactiver pour les jeux et les films. Environ 3 % d'un cœur.

Tout le reste est réglé pour la fidélité, sans curseur : image nette (aucun étalement), pièce
virtuelle automatique au casque seulement, marge apprise toute seule, volume réglé dans Windows et
lu sur la vraie sortie. Le rendu casque utilise la HRTF KEMAR intégrée au cœur Rust.

Pour lire un film ou une musique, utilisez votre lecteur habituel (par exemple BJMPC Player) :
Spatial3D spatialise tout ce que joue Windows.

Fermer la fenêtre la réduit dans la **zone de notification** (icône près de l'horloge : clic pour
rouvrir, clic droit pour activer/arrêter le son 3D ou quitter). **Quitter rétablit le son direct
des autres applications. La sortie par défaut de Windows n’est pas changée.**

La ligne de commande reste disponible : `spatial3d-cli` (voir plus bas).

## Comment il décide du placement

1. **Lecture de l'entrée** : en temps réel, une stéréo (gauche et droite), parce que Windows a déjà
   mélangé chaque application. Pour un fichier WAV, le masque de canaux du fichier. Chaque canal devient une **source virtuelle**
   placée à sa position normalisée (ITU-R BS.775 / BS.2051) : avant ±30°, surround 5.1 à ±110°,
   côtés 7.1 à ±90°, arrières à ±135°, hauteurs à 45° d'élévation…
2. **Lecture de la configuration Windows** (WASAPI) : périphérique par défaut, type (casque, enceintes,
   HDMI), format de mixage et la configuration choisie dans *Panneau de configuration > Son > Configurer*.
3. **Placement** :
   - **Enceintes** → **VBAP** (Vector Base Amplitude Panning). Chaque source est jouée par la paire
     (ou le triangle, s'il y a des enceintes en hauteur) d'enceintes qui l'entoure, avec une puissance
     constante. Quand l'enceinte existe à la bonne place, le canal passe tel quel ; sinon une image
     fantôme est créée au bon angle. Des enceintes *imaginaires* ferment la sphère (sons sous l'horizon,
     zénith sans plafonnier). En stéréo, l'arrière est replié vers l'avant comme un downmix classique.
   - **Casque** → **binaural mesuré**. Chaque source virtuelle reçoit la réponse d'une vraie tête :
     l'**HRTF KEMAR** (MIT Media Lab, 710 directions) est **intégrée au programme**, égalisée en champ
     diffus (le timbre reste neutre, seule la direction change). Entre deux directions mesurées, les trois
     mesures qui **entourent** la direction voulue (triangle sur la sphère) sont mélangées selon leurs
     coordonnées barycentriques, après avoir été recalées **à la fraction d'échantillon** sur leur
     début (sinc fenêtrée) : l'écart de temps entre oreilles (ITD) varie de façon continue, sans
     palier de 21 µs (au plus 1 µs par pas de 0,1°, 32,5° tombe à 0,3 µs du milieu de 30° et 35°),
     et un haut-parleur virtuel ou une réflexion tombe exactement à l'angle voulu. Le rendu actif
     utilise cette KEMAR, dans le cœur Rust. La pièce virtuelle (réflexions et réverbération) est
     dans le moteur Rust, au casque seulement.
   - **LFE** → caisson s'il existe, sinon avant gauche/droite à −6 dB.
4. **Sécurité** : limiteur crête en sortie (pas de saturation quand on replie 12 canaux sur 2).

### Fichiers Ambisonique
Les fichiers **AmbiX** (ACN/SN3D, vidéos 360° YouTube, enregistrements Zoom H3-VR…) d'ordre 1 ou 2
sont décodés sur 12 directions uniformes (icosaèdre, pondération max-rE), elles-mêmes placées par VBAP
ou HRTF : c'est la méthode **AllRAD**, qui marche sur n'importe quelle disposition, même irrégulière.
En ligne de commande, forcez l'interprétation AmbiX d'un WAV 4 ou 9 canaux avec `--ambisonique`.

## Mode temps réel

```
Autres applications ──▶ capture Windows (stéréo) ──▶ Spatial3D ──▶ vraie sortie
                         son direct baissé            VBAP / HRTF    (casque, enceintes)
```

Windows 10 version 2004 ou plus récent permet de capturer le son des **autres** applications, sans
reprendre la sortie de Spatial3D. Pendant ce temps, Spatial3D baisse le volume de session de ces
applications, pour que seul le son spatialisé sorte des haut-parleurs, puis le rétablit à l’arrêt.
**La sortie par défaut de Windows n’est pas changée.** Rien d’autre ne s’installe.

**Limite :** cette capture est **stéréo**. Windows a déjà mélangé chaque application avant que
Spatial3D puisse la lire. Les positions 5.1 et 7.1 d’un jeu ou d’un film ne sont donc pas conservées
en temps réel. Un mode multicanal sans ce mélange n’existe pas dans Windows pour une application
ordinaire. Les fichiers WAV 5.1, 7.1 et 7.1.4 restent spatialisables en ligne de commande.

Au lancement (bouton « Activer le son 3D », ou `spatial3d-cli --temps-reel`) :
1. Spatial3D choisit la vraie sortie (casque ou enceintes) et n’y touche pas comme périphérique par défaut ;
2. il capture la stéréo des autres applications et baisse leur son direct ;
3. le son est spatialisé et envoyé à la vraie sortie ;
4. **fermer la fenêtre (ou Ctrl+C) rétablit le volume des autres applications.** Après un plantage :
   menu Démarrer > Spatial3D > *Spatial3D - retablir le son* (`spatial3d-cli --restaurer`), ou
   Options > « Rétablir le son normal ».

La ligne d'état affiche la marge de sécurité, le point bas du tampon, la dérive d'horloge estimée,
la fréquence reçue et les coupures :

```
  En direct | marge  20 ms (mini 18.7) | derive  +42 ppm | entree 48002 Hz | coupures 1 | pertes capture 0
```

La capture et la carte de sortie n'ont pas exactement la même horloge. Ce que fait Spatial3D pour éviter les pops :

- **rééchantillonnage continu** piloté par un régulateur PI qui vise le *point bas* du tampon (pas sa
  moyenne) ; correction plafonnée à ±0,2 % (inaudible). Le rééchantillonneur est un **sinc fenêtré
  Kaiser polyphase** (48 points) : réponse plate à ±0,001 dB jusqu'à 18 kHz et rapport signal/bruit
  de 93 à 98 dB, là où l'ancienne interpolation cubique tombait à 29 dB à 10 kHz (−2,3 dB à 18 kHz) ;
- **marge auto-ajustée dans les deux sens** : chaque coupure ajoute 3 ms ; sans coupure, la marge
  redescend seule de 1 ms par minute jusqu'à **12 ms** (sans repasser sous le niveau d'une coupure des
  30 dernières minutes) : la latence se resserre tant que tout est stable, sans descendre au point où
  le moindre pic d'un pilote (Wi-Fi, carte graphique…) vide le tampon ;
- **repli automatique en latence standard** : avec la latence minimale, 3 coupures en moins de
  2 minutes (hors démarrage) font repasser Spatial3D en périodes de 10 ms, mémorisées et signalées
  dans la fenêtre (recochez « Latence minimale » pour réessayer) ;
- **origine des coupures affichée** : « Coupures » détaille *sortie* (tampon de Spatial3D vidé) et
  *capture* (son perdu avant Spatial3D) ;
- **processus protégé** : priorité « au-dessus de la normale » et exclusion de l'économie d'énergie
  de Windows 11 (EcoQoS), qui bride les applications réduites ou en arrière-plan et provoque des
  craquements ;
- **fondus de 2 ms** à chaque discontinuité : si le tampon se vide, le son s'éteint en douceur puis
  revient en fondu ; s'il déborde (après une pause ou une sortie de veille), fondu enchaîné ;
- **volume de la vraie sortie** : en mode partagé, Windows applique déjà le curseur et la sourdine
  de la carte. En exclusif sur une carte sans volume matériel, Spatial3D l'applique lui-même ;
- **limiteur à anticipation** (1,5 ms) : le gain baisse *avant* une crête, sans saut ;
- **transfert capture → rendu sans verrou** (anneau à un producteur et un consommateur) et **aucune
  allocation** dans les fils audio ; dénormaux désactivés (FTZ/DAZ) pour éviter les pics de calcul ;
- **latence minimale** (activée par défaut, Réglages > Temps réel, ou `--latence-standard` pour la
  couper) : sous Windows 10/11, capture et sortie partagées passent par **IAudioClient3** à la période
  la plus courte du pilote (souvent 2,7 ms au lieu de 10 ms) ; en exclusif, période matérielle minimale.
  Repli automatique sur les périodes standard si le pilote ne le permet pas ;
- **priorité « Pro Audio »** (MMCSS) pour les fils audio : un jeu qui charge le processeur ne les
  retarde plus ;
- **sortie WASAPI exclusive** en option (Réglages > Temps réel, ou `--exclusif`) : Spatial3D parle
  directement à la carte son, sans le mélangeur de Windows ; repli automatique en partagé si la carte
  refuse (déjà utilisée, exclusif interdit dans ses propriétés).

**Vérifier le mode WASAPI** : l'état (onglet Temps réel) affiche le format réellement envoyé, par exemple
« exclusif — entier 24 bits, 48000 Hz, 2 canaux, période 3.0 ms (directement à la carte son) » ou
« partagé faible latence (IAudioClient3) — flottant 32 bits, 48000 Hz, 2 canaux, période 2.7 ms… ».
La ligne « Latence estimée » additionne période de capture + marge + traitement (bloc HRTF, limiteur) +
tampon de sortie ; survolez-la pour le détail. En exclusif, Spatial3D
disparaît aussi du mélangeur de volume de Windows et les autres sons de cette carte se taisent.

Les pertes de capture comptent les trous signalés par Windows *avant* Spatial3D.

Options : `--vers "Realtek"` (choisir la vraie sortie, mémorisée), `--latence 40` (marge de départ plus
grande, 12 ms minimum), `--sortie casque`, `--peripheriques` (liste des périphériques),
`--exclusif` (sortie WASAPI exclusive), `--latence-standard` (périodes WASAPI de 10 ms).

Bon à savoir :
- Prérequis : Windows 10 version 2004 ou plus récent, ou Windows 11.
- La capture temps réel est stéréo. Les hauteurs 7.1.4 restent disponibles pour un rendu de fichier WAV.
- Si une ancienne installation avait mis un câble virtuel en sortie par défaut, Spatial3D remet la
  vraie carte au démarrage du son 3D. Il ne choisit jamais un câble comme sortie.

## Ligne de commande (`spatial3d-cli`)

```
spatial3d-cli <fichier.wav> [options]

  Lit les WAV PCM 8/16/24/32 bits et flottants 32/64 bits, y compris WAVE_FORMAT_EXTENSIBLE
  (masque de canaux 5.1, 7.1, 7.1.4…). Pour un autre format, convertissez d'abord en WAV.

  --sortie <disposition>  auto (defaut), casque, 2.0, 2.1, 3.0, quad, 5.0, 5.1, 7.1,
                          5.1.2, 5.1.4, 7.1.2, 7.1.4
  --wav <fichier.wav>     rendu dans un fichier au lieu de la lecture
  --piece <0..1>          piece virtuelle au casque (defaut 0.15)
  --8d                    casque : effet 8D, la scene tourne autour de la tete (un tour en 10 s)
  --ambisonique           force l'interpretation AmbiX
  --volume <dB>           gain general
  --info                  analyse + plan de placement, sans jouer
  --dispositions          liste les dispositions connues
```

Exemples :

```
spatial3d-cli concert.wav --info
spatial3d-cli film_71.wav --sortie casque
spatial3d-cli film_714.wav --sortie 5.1 --wav film_51.wav
spatial3d-cli ambix.wav --ambisonique --sortie casque
spatial3d-cli --temps-reel                 (son de Windows en direct, sans interface)
```

## Installer

Dans les [Releases](https://github.com/traekperso-lgtm/BJMPC-Spatial3D/releases), téléchargez
`Spatial3D-<version>-Setup.exe` et lancez-le :

- installation dans `%LOCALAPPDATA%\Spatial3D`, sans droits administrateur ; raccourcis Bureau et menu
  Démarrer (*Spatial3D*, *Spatial3D - retablir le son*) ;
- aucun câble virtuel, aucun redémarrage, aucun droit administrateur ;
- **mise à jour** : relancez simplement le nouvel installateur. Spatial3D ouvert est arrêté, le volume
  des autres applications est rétabli, les réglages (positions d'enceintes, options) sont conservés ;
- **désinstallation** depuis Paramètres > Applications : Spatial3D est arrêté, le volume des autres
  applications rétabli et le démarrage avec Windows retiré.

Tant que la version n’est pas publiée dans les Releases, l’exécutable se télécharge dans l’onglet
**Actions** du dépôt, exécution de la branche, artefacts `Spatial3D-Setup` et `Spatial3D-win64`.

L'installateur n'est pas signé : si SmartScreen affiche « Éditeur inconnu », cliquez sur
« Informations complémentaires » puis « Exécuter quand même ».

## Compiler

### Le plus simple : GitHub Actions
Le workflow `.github/workflows/windows.yml` lance les tests Rust, compile `Spatial3D.exe` et
`spatial3d-cli.exe`, lance les tests de l’hôte, et publie le zip portable `Spatial3D-win64-zip`,
le dossier `Spatial3D-win64` ainsi que l’installateur `Spatial3D-Setup` dans l’onglet **Actions**.
Une nouvelle version sur `main` crée aussi une Release.

### En local : double-clic sur `build-windows.bat`
Le script fait tout, sans rien installer à la main :

1. installe **CMake** et les **outils de compilation C++ Microsoft** s'ils manquent (via `winget`,
   environ 3 Go, Windows demande une fois l'autorisation administrateur) ;
2. compile et lance les tests ;
3. installe le programme dans `%LOCALAPPDATA%\Spatial3D` et crée les raccourcis **Spatial3D**
   (Bureau, menu Démarrer). Une version déjà ouverte est fermée et le volume des autres
   applications est rétabli ; les anciennes DLL FFmpeg et l'ancien raccourci *Envoyer vers* sont supprimés.

Ensuite : lancez Spatial3D depuis le Bureau. Relancer le script met à jour l'installation.

> Si le dossier vient d'un zip téléchargé, faites d'abord **clic droit sur le zip > Propriétés >
> Débloquer**, sinon Windows SmartScreen bloque le `.bat`.
> Prérequis : Windows 10 version 2004 ou plus récent, ou Windows 11, avec `winget`.

Cœur Rust : voir [`rust/README.md`](rust/README.md).
`cd rust && cargo test --workspace --release`. L’application Windows n’utilise plus que ce
moteur pour le casque, les enceintes et l’effet 8D. La chaîne WASAPI est le crate
`spatial3d-wasapi`. L’ancien double moteur C++ est dans [`ARCHIVES/`](ARCHIVES/LISEZMOI.md).

## Architecture

| Fichier | Rôle |
|---|---|
| `src/gui_main.cpp` | Application Windows : fenêtre Direct3D 11 (rafraîchissement économe), zone de notification, instance unique |
| `src/ui.*` | Interface Dear ImGui (portable) : onglets, vue de la scène, VU-mètres, réglages |
| `src/engine.*` | Pont `LiveEngine` vers le temps réel Rust ; réglages persistants |
| `src/wav_reader.*` / `wav_writer.*` | Lecture et écriture WAV (PCM/flottant, EXTENSIBLE) pour la ligne de commande |
| `src/layout.*` | Dispositions (masques identiques à `SPEAKER_*` de Windows) et positions normalisées |
| `src/sources.*` | Sources virtuelles : 1 par canal, ou décodage Ambisonique |
| `src/renderer.*` | Pont C++ vers le rendu Rust |
| `src/dsp.*` | Pont C++ : limiteur, alignement de distance ; FTZ/DAZ |
| `rust/spatial3d-core` | Seul moteur de spatialisation : HRTF KEMAR, VBAP, Ambisonique, 8D |
| `rust/spatial3d-engine` | Moteur temps réel : capture compensée, anneau, dérive, mixage, pièce, distances, limiteur |
| `ARCHIVES/` | Ancien hôte C++ du moteur, et version d’avant l’allègement |
| `src/wasapi_output.*` | Pont C++ vers la chaîne WASAPI Rust : périphériques, lecture, volume |
| `src/direct_capture.*` | Pont C++ : disponibilité de la capture et rétablissement des volumes |
| `rust/spatial3d-wasapi` | WASAPI en Rust : périphériques, lecture, capture, volume |
| `src/live.*` | Mode temps réel en ligne de commande, via `LiveEngine` |
| `src/live_core.*` | Pont C++ : anneau, rééchantillonneur et régulateur de dérive |
| `tests/test_core.cpp` | 82 vérifications (effet 8D, plancher de marge, HRTF interpolée à la fraction d'échantillon, marge qui se resserre, distance au casque, HRTF, distances, fidélité du rééchantillonneur, positions d’enceintes, identités, downmix, hauteurs, Ambisonique, ITD/ILD, dérive, limiteur, absence de clics, anneau, convolution, WAV) |

## Limites connues

- **Menu « Son spatial » de Windows** : Windows n'autorise pas un éditeur indépendant à y ajouter son
  format (réservé à Microsoft, Dolby, DTS). Spatial3D est donc un moteur à part, pas une entrée de ce menu.
  En mode casque, **désactivez Windows Sonic / Dolby Atmos for Headphones** pour éviter un double traitement.
- **Dolby Atmos / DTS:X** : les applis ne transmettent que le « lit » 7.1 ; les objets (et leurs
  métadonnées de position) ne sont pas accessibles sans licence Dolby/DTS.
- **Temps réel stéréo** : sans changer la sortie de Windows, on ne récupère que le mélange déjà
  fait par Windows. Les positions 5.1 et 7.1 d’un jeu ne sont pas séparables dans ce mode.

## Pistes pour la suite

- Calibration : angles et distances réels des enceintes (retards et niveaux)
- Suivi de tête (webcam ou capteur) pour le casque

## Crédits

HRTF : *Bill Gardner et Keith Martin, « HRTF Measurements of a KEMAR Dummy-Head Microphone », MIT Media
Lab, 1994* — données fournies sans restriction d'usage, citation des auteurs demandée.
