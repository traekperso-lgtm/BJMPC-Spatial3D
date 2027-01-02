// Spatial3D — mode temps réel en ligne de commande (Windows)
#pragma once
#include "engine.h"
#include <atomic>
#include <string>

namespace s3d {

struct LiveArgs {
    std::string outputName;       // vraie sortie (partie du nom ; mémorisée)
    std::string sortie = "auto";  // disposition forcée
    std::string sofa;
    double spread = 0, room = -1, gainDb = 0;
    int latencyMs = 0;            // marge initiale (0 = marge apprise ; jamais moins de 12 ms)
    bool exclusive = false;       // sortie WASAPI exclusive
    bool rotate8d = false;        // casque : effet 8D
    bool standardLatency = false; // désactive la période WASAPI minimale
};

int runLive(const LiveArgs& a, std::atomic<bool>& stop);
int listDevices();
int restoreOutput();

} // namespace s3d
