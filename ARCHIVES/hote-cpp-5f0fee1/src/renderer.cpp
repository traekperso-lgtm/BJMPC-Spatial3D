#include "renderer.h"
#include "dsp.h"
#include "rust_engine.h"
#include <algorithm>
#include <cmath>
#include <cstdio>
#include <sstream>

namespace s3d {

bool sofaSupported() { return false; }

static std::vector<S3dSpeaker> toSpeakers(const Layout& out) {
    std::vector<S3dSpeaker> speakers;
    speakers.reserve(out.speakers.size());
    for (const auto& sp : out.speakers) {
        S3dSpeaker s{};
        s.azimuth_deg = (float)sp.az;
        s.elevation_deg = (float)sp.el;
        s.lfe = sp.lfe ? 1 : 0;
        speakers.push_back(s);
    }
    return speakers;
}

std::vector<float> buildSpeakerMatrix(const std::vector<VirtualSource>& src, int inCh,
                                      const Layout& out, const RenderOptions& opt) {
    const int O = (int)out.speakers.size();
    std::vector<float> M((size_t)O * inCh, 0.f);
    const auto speakers = toSpeakers(out);
    const int lfeOut = [&] {
        for (int i = 0; i < O; ++i) if (out.speakers[i].lfe) return i;
        return -1;
    }();
    const int fl = out.indexOf(CH_FL), fr = out.indexOf(CH_FR), fc = out.indexOf(CH_FC);
    std::vector<float> g(O, 0.f);
    for (const auto& s : src) {
        std::fill(g.begin(), g.end(), 0.f);
        if (s.lfe) {
            if (lfeOut >= 0) g[lfeOut] = 1.f;
            else if (fl >= 0 && fr >= 0) { g[fl] = (float)opt.lfeToMains; g[fr] = (float)opt.lfeToMains; }
            else if (fc >= 0) g[fc] = (float)(opt.lfeToMains * std::sqrt(2.0));
            else for (int i = 0; i < O; ++i) g[i] = (float)(opt.lfeToMains / std::sqrt((double)O));
        } else if (!speakers.empty()) {
            s3d_speaker_gains(speakers.data(), (uint32_t)speakers.size(), (float)s.az, (float)s.el, g.data());
        }
        for (int o = 0; o < O; ++o)
            for (int i = 0; i < inCh; ++i)
                M[(size_t)o * inCh + i] += g[o] * s.w[i];
    }
    return M;
}

class RustRenderer : public Renderer {
public:
    bool init(const std::vector<VirtualSource>& src, int inCh, const Layout& out, double fs,
              const RenderOptions& opt, std::string& err) {
        if (inCh <= 0 || inCh > 16) { err = "Nombre de canaux d'entree hors limites"; return false; }
        in_ = inCh;
        fs_ = fs;
        outLay_ = out;
        opt_ = opt;
        headphones_ = out.headphones;
        src_ = src;
        spatial_.clear();
        lfe_.clear();
        for (int i = 0; i < (int)src.size(); ++i) (src[i].lfe ? lfe_ : spatial_).push_back(i);
        if ((int)spatial_.size() > 16) { err = "Trop de sources pour le moteur Rust"; return false; }

        poses_.resize(spatial_.size());
        for (size_t k = 0; k < spatial_.size(); ++k) {
            const auto& s = src[spatial_[k]];
            poses_[k] = S3dPose{ (float)s.az, (float)s.el, (float)s.dist, 1.f };
        }
        auto speakers = toSpeakers(out);
        if (!headphones_ && speakers.empty()) { err = "Disposition de sortie vide"; return false; }
        if (spatial_.empty()) {
            outCh_ = headphones_ ? 2 : (int)out.speakers.size();
        } else {
            eng_ = s3d_engine_create((float)fs, (uint32_t)spatial_.size(), headphones_ ? 1u : 0u,
                                     speakers.empty() ? nullptr : speakers.data(), (uint32_t)speakers.size(),
                                     poses_.data(), (uint32_t)poses_.size());
            if (!eng_) { err = "Moteur Rust refuse la configuration"; return false; }
            outCh_ = (int)s3d_engine_out_channels(eng_);
        }
        mix_.assign((size_t)kChunk * std::max<size_t>(spatial_.size(), 1), 0.f);
        mono_.assign(kChunk, 0.f);
        lfeBuf_.assign(kChunk, 0.f);
        room_.init(fs);
        rotate_ = headphones_ && opt.rotatePeriodSec > 0 && eng_;
        rotDeg_ = 0;
        lfeOut_ = -1;
        if (!headphones_) {
            for (int i = 0; i < (int)out.speakers.size(); ++i)
                if (out.speakers[i].lfe) lfeOut_ = i;
        }
        return outCh_ > 0;
    }
    ~RustRenderer() override { if (eng_) s3d_engine_destroy(eng_); }
    int inChannels() const override { return in_; }
    int outChannels() const override { return outCh_; }
    void process(const float* in, float* out, size_t frames) override {
        size_t done = 0;
        while (done < frames) {
            const size_t n = std::min(frames - done, (size_t)kChunk);
            renderChunk(in + done * (size_t)in_, out + done * (size_t)outCh_, n);
            done += n;
        }
    }
    std::string describe() const override {
        std::ostringstream ss;
        if (headphones_) {
            ss << "Rendu casque binaural (moteur Rust, HRTF KEMAR, piece "
               << (int)std::lround(opt_.room * 100) << " %";
            if (rotate_) ss << ", effet 8D";
            ss << ")\n";
        } else {
            ss << "Rendu haut-parleurs (" << outLay_.name << ", VBAP Rust)\n";
        }
        for (int i : spatial_) {
            char b[96];
            snprintf(b, sizeof b, "  %-18s -> az %4.0f el %3.0f  %.2f m\n",
                     src_[i].label.c_str(), src_[i].az, src_[i].el, src_[i].dist);
            ss << b;
        }
        for (int i : lfe_) ss << "  " << src_[i].label << " -> LFE\n";
        return ss.str();
    }

private:
    static constexpr int kChunk = 64;
    std::vector<float> lfeBuf_;

    void mixSource(const VirtualSource& s, const float* in, size_t frames, float* dst) {
        for (size_t n = 0; n < frames; ++n) {
            float acc = 0.f;
            const float* x = in + n * (size_t)in_;
            const int wch = std::min(in_, (int)s.w.size());
            for (int c = 0; c < wch; ++c) acc += s.w[c] * x[c];
            dst[n] = acc;
        }
    }

    void applyRotation(size_t frames) {
        if (!rotate_ || !eng_) return;
        for (size_t k = 0; k < spatial_.size(); ++k) {
            poses_[k].azimuth_deg = (float)(src_[spatial_[k]].az + rotDeg_);
        }
        s3d_engine_set_poses(eng_, poses_.data(), (uint32_t)poses_.size());
        rotDeg_ += 360.0 * (double)frames / (opt_.rotatePeriodSec * fs_);
        if (rotDeg_ >= 360.0) rotDeg_ -= 360.0;
    }

    void renderChunk(const float* in, float* out, size_t frames) {
        std::fill(out, out + frames * (size_t)outCh_, 0.f);
        applyRotation(frames);
        const size_t ns = spatial_.size();
        if (eng_ && ns) {
            for (size_t n = 0; n < frames; ++n) {
                for (size_t k = 0; k < ns; ++k) {
                    const auto& s = src_[spatial_[k]];
                    float acc = 0.f;
                    const float* x = in + n * (size_t)in_;
                    const int wch = std::min(in_, (int)s.w.size());
                    for (int c = 0; c < wch; ++c) acc += s.w[c] * x[c];
                    mix_[n * ns + k] = acc;
                }
            }
            s3d_engine_process(eng_, mix_.data(), out, (uint32_t)frames);
        }
        if (!lfe_.empty()) {
            std::fill(lfeBuf_.begin(), lfeBuf_.begin() + (std::ptrdiff_t)frames, 0.f);
            for (int i : lfe_) {
                mixSource(src_[i], in, frames, mono_.data());
                for (size_t n = 0; n < frames; ++n) lfeBuf_[n] += mono_[n];
            }
            const float g = (float)opt_.lfeToMains;
            if (headphones_) {
                for (size_t n = 0; n < frames; ++n) {
                    out[2 * n] += g * lfeBuf_[n];
                    out[2 * n + 1] += g * lfeBuf_[n];
                }
            } else if (lfeOut_ >= 0) {
                for (size_t n = 0; n < frames; ++n) out[n * (size_t)outCh_ + (size_t)lfeOut_] += lfeBuf_[n];
            } else {
                const int fl = outLay_.indexOf(CH_FL), fr = outLay_.indexOf(CH_FR);
                if (fl >= 0 && fr >= 0) {
                    for (size_t n = 0; n < frames; ++n) {
                        out[n * (size_t)outCh_ + (size_t)fl] += g * lfeBuf_[n];
                        out[n * (size_t)outCh_ + (size_t)fr] += g * lfeBuf_[n];
                    }
                }
            }
        }
        if (headphones_ && opt_.room > 0 && ns) {
            const float sn = 1.f / std::sqrt((float)ns);
            for (size_t n = 0; n < frames; ++n) {
                float acc = 0.f;
                for (size_t k = 0; k < ns; ++k) acc += mix_[n * ns + k];
                mono_[n] = acc * sn;
            }
            room_.process(mono_.data(), out, frames, (float)opt_.room);
        }
    }

    int in_ = 0, outCh_ = 0, lfeOut_ = -1;
    double fs_ = 48000, rotDeg_ = 0;
    bool headphones_ = false, rotate_ = false;
    Layout outLay_;
    RenderOptions opt_;
    std::vector<VirtualSource> src_;
    std::vector<int> spatial_, lfe_;
    std::vector<S3dPose> poses_;
    S3dEngine* eng_ = nullptr;
    std::vector<float> mix_, mono_;
    RoomReverb room_;
};

std::unique_ptr<Renderer> makeRenderer(const std::vector<VirtualSource>& src, int inCh, const Layout& out,
                                       double fs, const RenderOptions& opt, std::string& err) {
    auto r = std::make_unique<RustRenderer>();
    if (!r->init(src, inCh, out, fs, opt, err)) return nullptr;
    return r;
}

} // namespace s3d
