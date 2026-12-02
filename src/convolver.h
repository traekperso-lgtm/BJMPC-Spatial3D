// Spatial3D — convolution partitionnée uniforme (UPOLS) pour les HRTF mesurées.
// La réponse (souvent 256 à 1500 points avec les réflexions) est découpée en tranches de B
// échantillons : la latence n'est que d'un bloc (128 éch. = 2,7 ms à 48 kHz).
// Allègement :
//  - deux sources réelles par FFT (a + j·b), séparées ensuite par symétrie : FFT directes divisées par 2 ;
//  - les deux oreilles dans une seule FFT inverse (gauche en partie réelle, droite en imaginaire) ;
//  - données rangées en tableaux séparés (réels / imaginaires) : boucles vectorisées par le compilateur ;
//  - facteurs d'échelle (1/2 de la séparation, 1/M de la FFT inverse) intégrés aux filtres.
#pragma once
#include <utility>
#include <vector>

namespace s3d {

// FFT complexe radix 2, données séparées (re[], im[]), sans branchement dans les boucles.
// Non normalisée dans les deux sens.
class Fft {
public:
    void init(int n);
    void forward(float* re, float* im) const { run(re, im, twi_.data()); }
    void inverse(float* re, float* im) const { run(re, im, twiInv_.data()); }
    int size() const { return n_; }
private:
    void run(float* re, float* im, const float* twi) const;
    int n_ = 0;
    std::vector<float> twr_, twi_, twiInv_;   // twiddles étage par étage, contigus
    std::vector<std::pair<int, int>> swaps_;  // permutation bit-reverse
};

class PartitionedConvolver {
public:
    // hl[s] / hr[s] : réponses gauche/droite de la source s
    void init(const std::vector<std::vector<float>>& hl, const std::vector<std::vector<float>>& hr, int block = 128);
    int block() const { return B_; }
    int partitions() const { return P_; }
    // in[s] : B échantillons de la source s ; outLR : B trames stéréo (ajoutées)
    void processBlock(const float* const* in, float* outLR);
private:
    int S_ = 0, B_ = 128, M_ = 256, P_ = 1, pos_ = 0;
    Fft fft_;
    // H[s][p] : spectre (HL + j·HR) de la tranche p, M points re puis M points im
    std::vector<float> H_;
    // fdl[s][slot] : spectres des entrées passées (ligne à retard fréquentielle)
    std::vector<float> fdl_;
    std::vector<float> hist_;        // [s][2B] : fenêtre glissante d'entrée (overlap-save)
    std::vector<float> zr_, zi_, yr_, yi_;
    float* spec(std::vector<float>& v, int s, int p) { return &v[((size_t)s * P_ + p) * 2 * M_]; }
};

} // namespace s3d
