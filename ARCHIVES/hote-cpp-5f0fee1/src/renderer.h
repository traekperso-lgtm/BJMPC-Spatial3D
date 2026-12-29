// Spatial3D — rendu hôte. La spatialisation (HRTF, VBAP, 8D) passe par le cœur Rust.
#pragma once
#include "layout.h"
#include "sources.h"
#include <memory>
#include <string>
#include <vector>

namespace s3d {

static constexpr double kRotation8dPeriodSec = 10;

struct RenderOptions {
    double spreadDeg = 0;       // conservé pour les réglages ; l’étalement C++ est dans ARCHIVES
    double lfeToMains = 0.5;
    double room = 0.15;
    std::string sofaPath;       // ignoré : HRTF KEMAR du cœur Rust
    double rotatePeriodSec = 0;
};

class Renderer {
public:
    virtual ~Renderer() = default;
    virtual int inChannels() const = 0;
    virtual int outChannels() const = 0;
    virtual void process(const float* in, float* out, size_t frames) = 0;
    virtual std::string describe() const = 0;
    virtual int latencyFrames() const { return 0; }
};

std::unique_ptr<Renderer> makeRenderer(const std::vector<VirtualSource>& sources, int inChannels,
                                       const Layout& out, double sampleRate,
                                       const RenderOptions& opt, std::string& err);

std::vector<float> buildSpeakerMatrix(const std::vector<VirtualSource>& sources, int inChannels,
                                      const Layout& out, const RenderOptions& opt);

bool sofaSupported();

} // namespace s3d
