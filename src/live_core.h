// Spatial3D — briques portables du mode temps réel
// La capture et la carte de sortie n'ont jamais exactement la même horloge, et une carte
// virtuelle livre le son par paquets irréguliers. On rééchantillonne donc en continu avec un rapport
// ajusté par un régulateur PI qui surveille le POINT BAS du tampon (et non sa moyenne, faussée par
// les paquets), et la marge de sécurité grandit automatiquement après une coupure.
#pragma once
#include <cstddef>
#include <atomic>
#include <vector>

namespace s3d {

// Tampon circulaire sans verrou, un producteur (capture) / un consommateur (rendu) :
// aucun des deux fils n'attend jamais l'autre, aucune allocation après init().
class SpscRing {
public:
    ~SpscRing();
    void init(size_t capacityFloats);
    size_t push(const float* x, size_t n, size_t channels = 1);  // écrit uniquement des trames entières, résultat en échantillons
    size_t pop(float* dst, size_t max);       // renvoie le nombre lu
    size_t available() const;
private:
    void* h_ = nullptr;
};

// Rééchantillonneur multicanal à rapport variable (interpolation d'Hermite)
// Rééchantillonneur à rapport variable : sinc fenêtrée (Kaiser) polyphase, 48 points, 256 phases
// interpolées. Bande passante plate jusqu'à ~20 kHz à 48 kHz, repliement < -70 dB, latence 24 éch.
// (remplace l'interpolation cubique, qui atténuait les aigus et les modulait au gré de la dérive).
class AdaptiveResampler {
public:
    ~AdaptiveResampler();
    static constexpr int kHalf = 24;          // demi-longueur du filtre (latence en trames d'entrée)
    void init(int channels, size_t capacityFrames = 192000);   // mémoire réservée d'avance
    // Coupure anti-repliement pour un rapport nominal (entrée / sortie) ; recalcule la table.
    void setNominalRatio(double ratio);
    void push(const std::vector<float>& interleaved);
    void push(const float* interleaved, size_t frames);
    double available() const;               // trames d'entrée non consommées
    // Produit `frames` trames ; `ratio` = trames d'entrée consommées par trame de sortie.
    size_t pull(float* out, size_t frames, double ratio);
    void dropOldest(double keepFrames);
    void reset();
private:
    void* h_ = nullptr;
    int ch_ = 2;
};

// Régulateur du rapport de rééchantillonnage
class DriftController {
public:
    ~DriftController();
    // Plancher de la marge : en dessous, le moindre pic d'un pilote (Wi-Fi, carte graphique…) ou un
    // paquet de capture en retard suffit à vider le tampon. 12 ms laissent de la place à ces aléas.
    static constexpr double kFloorMs = 12;
    // Une coupure interdit de redescendre à ce niveau pendant 30 min (au lieu de 10)
    static constexpr double kRememberSec = 1800;
    void init(double inRate, double outRate, double marginMs = 10, double maxMarginMs = 200);
    // À appeler après chaque bloc rendu, avec ce qui reste dans le tampon. Renvoie le rapport suivant.
    double update(double residualFrames, size_t outFrames);
    // Coupure : +3 ms de marge. Sans coupure, la marge redescend seule de 1 ms par minute jusqu'à
    // son plancher (kFloorMs), sans repasser sous le niveau d'une coupure des 30 dernières minutes.
    void onUnderrun();
    double ratio() const;
    double ppm() const;
    double driftPpm() const;     // dérive estimée (partie intégrale)
    double marginFrames() const;
    double primeFrames() const; // niveau de reprise après une coupure
    double marginMs() const;
    double lowMs() const;
private:
    void* h_ = nullptr;
};

// Étage d'entrée complet du temps réel : tampon + rééchantillonnage + régulation, avec FONDUS
// (2 ms) à chaque discontinuité pour qu'aucune coupure ne produise de clic :
//  - tampon presque vide : on joue ce qui reste en fondu de sortie, puis silence, puis fondu d'entrée ;
//  - tampon qui déborde (pause, veille…) : fondu enchaîné entre l'ancienne et la nouvelle position.
class LiveInputStage {
public:
    ~LiveInputStage();
    void init(int channels, double inRate, double outRate, int marginMs);
    void feed(const std::vector<float>& interleaved);
    void feed(const float* interleaved, size_t frames);
    // Remplit `frames` trames d'entrée ; sourceIdle = aucune donnée reçue récemment (pas une coupure)
    void produce(float* out, size_t frames, bool sourceIdle);
    const DriftController& controller() const { return dc_; }
    int underruns() const;
    int drops() const;
    bool priming() const { return false; }
private:
    void* h_ = nullptr;
    int ch_ = 2;
    DriftController dc_;
};

} // namespace s3d
