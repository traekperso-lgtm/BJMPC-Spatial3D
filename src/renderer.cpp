#include "renderer.h"
#include "rust_host.h"
#include <cstdio>
#include <sstream>

namespace s3d {

bool sofaSupported() { return false; }

static void fillSpeakers(const Layout& out, std::vector<S3dOutSpeaker>& speakers) {
    speakers.clear();
    for (const auto& sp : out.speakers) {
        S3dOutSpeaker s{};
        s.id = sp.id;
        s.az = (float)sp.az;
        s.el = (float)sp.el;
        s.dist = (float)sp.dist;
        s.lfe = sp.lfe ? 1 : 0;
        speakers.push_back(s);
    }
}

static void fillSources(const std::vector<VirtualSource>& src, std::vector<S3dSource>& out, std::vector<std::vector<float>>& weights) {
    weights.clear();
    out.clear();
    weights.reserve(src.size());
    for (const auto& s : src) weights.push_back(s.w);
    for (size_t i = 0; i < src.size(); ++i) {
        S3dSource s{};
        s.az = (float)src[i].az;
        s.el = (float)src[i].el;
        s.dist = (float)src[i].dist;
        s.lfe = src[i].lfe ? 1 : 0;
        s.weight_count = (uint32_t)weights[i].size();
        s.weights = weights[i].data();
        out.push_back(s);
    }
}

std::vector<float> buildSpeakerMatrix(const std::vector<VirtualSource>& src, int inCh,
                                      const Layout& out, const RenderOptions&) {
    std::vector<S3dOutSpeaker> speakers;
    fillSpeakers(out, speakers);
    std::vector<S3dSource> sources;
    std::vector<std::vector<float>> weights;
    fillSources(src, sources, weights);
    std::vector<float> M((size_t)out.speakers.size() * (size_t)inCh, 0.f);
    if (!speakers.empty() && !M.empty())
        s3d_speaker_matrix(sources.data(), (uint32_t)sources.size(), (uint32_t)inCh,
                           speakers.data(), (uint32_t)speakers.size(), M.data());
    return M;
}

class RustRenderer : public Renderer {
public:
    ~RustRenderer() override { if (h_) s3d_renderer_destroy(h_); }
    bool init(const std::vector<VirtualSource>& src, int inCh, const Layout& out, double fs,
              const RenderOptions& opt, std::string& err) {
        std::vector<S3dOutSpeaker> speakers;
        fillSpeakers(out, speakers);
        std::vector<S3dSource> sources;
        fillSources(src, sources, weights_);
        char buf[256] = {};
        h_ = s3d_renderer_create(sources.data(), (uint32_t)sources.size(), (uint32_t)inCh,
                                 out.headphones ? 1 : 0, speakers.data(), (uint32_t)speakers.size(),
                                 (float)fs, (float)opt.room, (float)opt.rotatePeriodSec, buf, sizeof buf);
        if (!h_) { err = buf; return false; }
        s3d_renderer_channels(h_, &in_, &outCh_);
        return true;
    }
    int inChannels() const override { return in_; }
    int outChannels() const override { return outCh_; }
    void process(const float* in, float* out, size_t frames) override {
        if (h_) s3d_renderer_process(h_, in, out, (uint32_t)frames);
    }
    std::string describe() const override {
        char buf[1024] = {};
        if (h_) s3d_renderer_describe(h_, buf, sizeof buf);
        return buf;
    }
private:
    void* h_ = nullptr;
    int in_ = 0, outCh_ = 0;
    std::vector<std::vector<float>> weights_;
};

std::unique_ptr<Renderer> makeRenderer(const std::vector<VirtualSource>& src, int inCh, const Layout& out,
                                       double fs, const RenderOptions& opt, std::string& err) {
    auto r = std::make_unique<RustRenderer>();
    if (!r->init(src, inCh, out, fs, opt, err)) return nullptr;
    return r;
}

} // namespace s3d
