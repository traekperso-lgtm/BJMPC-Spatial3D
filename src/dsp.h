// Spatial3D — briques DSP : réverbération FDN, limiteur
#pragma once
#include <atomic>
#include <vector>
#include <cstddef>
#include <utility>

namespace s3d {

// Petite pièce (FDN 8 lignes, matrice de Hadamard) pour externaliser le rendu casque.
class RoomReverb {
public:
    void init(double fs, double rt60 = 0.35, double predelayMs = 12);
    // entrée mono, sortie stéréo décorrélée (ajoutée à outL/outR)
    void process(const float* in, float* outLR, size_t frames, float wet);
private:
    std::vector<float> unused_;
};

// Désactive les nombres dénormaux (très petits) dans le fil courant : sans cela, la queue d'une
// réverbération ou d'un filtre qui s'éteint peut ralentir le processeur d'un facteur 10 à 100.
void enableFlushToZero();

// Alignement temporel et de niveau par enceinte (distances réelles). Retard entier par canal ;
// tout changement de réglage passe par un fondu enchaîné de 10 ms entre l'ancien et le nouveau
// point de lecture : déplacer une enceinte en pleine écoute ne fait ni clic ni glissement de hauteur.
// setTargets() peut être appelé depuis un autre fil que process() (verrou de séquence, sans attente).
class DistanceAligner {
public:
    ~DistanceAligner();
    void init(int channels, double fs, double maxDelaySec = 0.02);
    void setTargets(const std::vector<double>& delaySec, const std::vector<double>& gain);
    void process(float* io, size_t frames);      // trames entrelacées, sur place
    bool active() const { return active_; }
    int maxDelayFrames() const { return 0; }
private:
    void* h_ = nullptr;
    int ch_ = 0;
    bool active_ = false;
};

// Limiteur crête lié sur tous les canaux, à anticipation (2 ms) : le gain descend en douceur AVANT
// la crête (filtre min glissant + moyenne glissante), sans jamais la laisser dépasser le seuil,
// puis remonte lentement. Ajoute une latence de 1 ms.
class Limiter {
public:
    ~Limiter();
    void init(double fs, int channels, float thresholdLin = 0.97f, double releaseMs = 120, double lookaheadMs = 1.5);
    void process(float* interleaved, size_t frames);
    float reductionDb() const;
    int latencyFrames() const;
private:
    void* h_ = nullptr;
};

} // namespace s3d
