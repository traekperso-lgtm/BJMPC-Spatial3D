#include "renderer.h"
#include "dsp.h"
#include "vbap.h"
#include "convolver.h"
#include "hrtf_builtin.h"
#include "rust_engine.h"
#include <algorithm>
#include <cmath>
#include <cstring>
#include <functional>
#include <cstdio>
#include <sstream>

#ifdef S3D_WITH_MYSOFA
#include <mysofa.h>
#endif

namespace s3d {

static constexpr double kPi = 3.14159265358979323846;

bool sofaSupported() {
#ifdef S3D_WITH_MYSOFA
    return true;
#else
    return false;
#endif
}

static std::string fmtDb(double g) {
    char b[32];
    if (g <= 1e-6) return "-inf";
    snprintf(b, sizeof b, "%+.1f dB", 20 * std::log10(g));
    return b;
}

static std::string speakerLabel(const Layout& L, int i) { return channelName(L.speakers[i].id); }

// =====================================================================================
//  Haut-parleurs : matrice de gains VBAP
// =====================================================================================
std::vector<float> buildSpeakerMatrix(const std::vector<VirtualSource>& src, int inCh,
                                      const Layout& out, const RenderOptions& opt) {
    const int O = (int)out.speakers.size();
    std::vector<float> M((size_t)O * inCh, 0.f);
    Panner panner(out);

    const int lfeOut = [&] { for (int i = 0; i < O; ++i) if (out.speakers[i].lfe) return i; return -1; }();
    const int fl = out.indexOf(CH_FL), fr = out.indexOf(CH_FR), fc = out.indexOf(CH_FC);

    for (const auto& s : src) {
        std::vector<double> g(O, 0.0);
        if (s.lfe) {
            if (lfeOut >= 0) g[lfeOut] = 1.0;
            else if (fl >= 0 && fr >= 0) { g[fl] = opt.lfeToMains; g[fr] = opt.lfeToMains; }
            else if (fc >= 0) g[fc] = opt.lfeToMains * std::sqrt(2.0);
            else for (int i = 0; i < O; ++i) g[i] = opt.lfeToMains / std::sqrt((double)O);
        } else {
            g = panner.gains(s.az, s.el, opt.spreadDeg);
        }
        for (int o = 0; o < O; ++o)
            for (int i = 0; i < inCh; ++i)
                M[(size_t)o * inCh + i] += (float)(g[o] * s.w[i]);
    }
    return M;
}

class MatrixRenderer : public Renderer {
public:
    MatrixRenderer(const std::vector<VirtualSource>& src, int inCh, const Layout& out, const RenderOptions& opt)
        : in_(inCh), out_((int)out.speakers.size()), layout_(out), src_(src), opt_(opt) {
        M_ = buildSpeakerMatrix(src, inCh, out, opt);
        Panner p(out);
        is3D_ = p.is3D();
        for (int o = 0; o < out_; ++o) {
            std::vector<std::pair<int, float>> row;
            for (int i = 0; i < in_; ++i) {
                const float g = M_[(size_t)o * in_ + i];
                if (std::fabs(g) > 1e-7f) row.push_back({ i, g });
            }
            rows_.push_back(std::move(row));
        }
    }
    int inChannels() const override { return in_; }
    int outChannels() const override { return out_; }
    void process(const float* in, float* out, size_t frames) override {
        for (size_t n = 0; n < frames; ++n) {
            const float* x = in + n * in_;
            float* y = out + n * out_;
            for (int o = 0; o < out_; ++o) {
                float acc = 0.f;
                for (auto& [i, g] : rows_[o]) acc += g * x[i];
                y[o] = acc;
            }
        }
    }
    std::string describe() const override {
        std::ostringstream ss;
        ss << "Rendu haut-parleurs (" << layout_.name << ", VBAP " << (is3D_ ? "3D" : "2D")
           << (opt_.spreadDeg > 0 ? ", etalement " + std::to_string((int)opt_.spreadDeg) + " deg" : "") << ")\n";
        const bool ambi = !src_.empty() && src_[0].label.rfind("Ambi", 0) == 0;
        if (ambi) {
            ss << "  Ambisonique decode sur 12 directions virtuelles puis VBAP (AllRAD)\n";
            for (int o = 0; o < out_; ++o) {
                ss << "  " << speakerLabel(layout_, o) << " <- ";
                for (int i = 0; i < in_ && i < 4; ++i) { char b[32]; snprintf(b, sizeof b, "%s%+.2f", i ? " " : "", M_[(size_t)o * in_ + i]); ss << b; }
                ss << (in_ > 4 ? " ..." : "") << "\n";
            }
            return ss.str();
        }
        Panner panner(layout_);
        for (const auto& s : src_) {
            char head[96];
            if (s.lfe) snprintf(head, sizeof head, "  %-18s (LFE)          -> ", s.label.c_str());
            else snprintf(head, sizeof head, "  %-18s az %4.0f el %3.0f -> ", s.label.c_str(), s.az, s.el);
            ss << head;
            // colonne d'entrée correspondant à cette source
            int col = 0; for (int i = 0; i < in_; ++i) if (s.w[i] != 0.f) { col = i; break; }
            bool first = true;
            for (int o = 0; o < out_; ++o) {
                const float g = M_[(size_t)o * in_ + col];
                if (g < 0.03f) continue;
                ss << (first ? "" : ", ") << speakerLabel(layout_, o) << " " << fmtDb(g);
                first = false;
            }
            if (first) ss << "(muet)";
            ss << "\n";
        }
        return ss.str();
    }
private:
    int in_, out_;
    Layout layout_;
    std::vector<VirtualSource> src_;
    RenderOptions opt_;
    std::vector<float> M_;
    std::vector<std::vector<std::pair<int, float>>> rows_;
    bool is3D_ = false;
};

// =====================================================================================
//  Casque : HRTF paramétrique (Brown & Duda 1998)
// =====================================================================================
class ParamEar {
public:
    void init(double fs, const Vec3& p, bool left, double az, double el) {
        const double a = 0.0875, c = 343.0;          // rayon de tête (m), vitesse du son
        const Vec3 ear{ 0, left ? 1.0 : -1.0, 0 };
        const double cosT = std::clamp(p.x * ear.x + p.y * ear.y + p.z * ear.z, -1.0, 1.0);
        const double theta = std::acos(cosT);        // angle source / axe de l'oreille

        // ITD (Woodworth / Brown-Duda), décalé pour rester positif, +2 éch. pour l'interpolation
        double T = theta < kPi / 2 ? -std::cos(theta) : (theta - kPi / 2);
        T = (T + 1.0) * a / c;
        delay_ = T * fs + 2.0;

        // Ombre de tête : H(s) = (1 + α τ s) / (1 + τ s), τ = a / 2c ; transformée bilinéaire
        const double thetaDeg = theta * 180 / kPi;
        const double alpha = 1.05 + 0.95 * std::cos(thetaDeg / 150.0 * kPi);
        const double tau = a / (2 * c), K = 2 * fs;
        const double a0 = 1 + tau * K;
        b0_ = (float)((1 + alpha * tau * K) / a0);
        b1_ = (float)((1 - alpha * tau * K) / a0);
        a1_ = (float)((1 - tau * K) / a0);

        // Échos du pavillon (indices d'élévation)
        static const double rho[5] = { 0.5, -1.0, 0.5, -0.25, 0.25 };
        static const double A[5] = { 1, 5, 5, 5, 5 };
        static const double B[5] = { 2, 4, 7, 11, 13 };
        static const double D[5] = { 1, 0.5, 0.5, 0.5, 0.5 };
        const double azEar = left ? az : -az;
        const double scale = fs / 44100.0;
        for (int k = 0; k < 5; ++k) {
            double t = A[k] * std::cos(azEar * kPi / 360.0) * std::sin(D[k] * (90.0 - el) * kPi / 180.0) + B[k];
            t = std::clamp(t * scale, 1.0, 60.0);
            tapI_[k] = (int)t; tapF_[k] = (float)(t - tapI_[k]);
            rho_[k] = (float)(rho[k] * 0.35);         // dosage modéré pour éviter la coloration
        }
        // Assombrissement des sources arrière (le pavillon masque les aigus)
        rear_ = (float)(0.55 * std::max(0.0, -p.x));
        lpA_ = (float)(1.0 - std::exp(-2 * kPi * 5000.0 / fs));
    }
    inline float tick(float x) {
        dl_[w_] = x;
        // lecture fractionnaire (Hermite)
        const int di = (int)delay_; const float f = (float)(delay_ - di);
        const int base = w_ - di - 1;
        const float ym1 = dl_[(base - 1) & 255], y0 = dl_[base & 255], y1 = dl_[(base + 1) & 255], y2 = dl_[(base + 2) & 255];
        const float mu = 1.f - f;
        const float c1 = 0.5f * (y1 - ym1), c2 = ym1 - 2.5f * y0 + 2.f * y1 - 0.5f * y2, c3 = 0.5f * (y2 - ym1) + 1.5f * (y0 - y1);
        const float d = ((c3 * mu + c2) * mu + c1) * mu + y0;
        w_ = (w_ + 1) & 255;
        // ombre de tête
        const float s = b0_ * d + b1_ * x1_ - a1_ * y1_;
        x1_ = d; y1_ = s;
        // pavillon
        ph_[pw_] = s;
        float o = s;
        for (int k = 0; k < 5; ++k) {
            const float a = ph_[(pw_ - tapI_[k]) & 63], b = ph_[(pw_ - tapI_[k] - 1) & 63];
            o += rho_[k] * (a + tapF_[k] * (b - a));
        }
        pw_ = (pw_ + 1) & 63;
        // arrière
        lp_ += lpA_ * (o - lp_);
        return (1.f - rear_) * o + rear_ * lp_;
    }
private:
    float dl_[256] = {}; int w_ = 0; double delay_ = 2;
    float b0_ = 1, b1_ = 0, a1_ = 0, x1_ = 0, y1_ = 0;
    float ph_[64] = {}; int pw_ = 0;
    int tapI_[5] = {}; float tapF_[5] = {}; float rho_[5] = {};
    float rear_ = 0, lp_ = 0, lpA_ = 0.5f;
};


#ifdef S3D_WITH_MYSOFA
static int lastAbove(const std::vector<float>& h, float relThr) {
    float pk = 0; for (float v : h) pk = std::max(pk, std::fabs(v));
    for (size_t i = h.size(); i-- > 0;) if (std::fabs(h[i]) > pk * relThr) return (int)i;
    return (int)h.size() - 1;
}
#endif

// Pièce virtuelle « casque » : réflexions précoces d'une pièce de salon (méthode des sources images,
// 1er ordre) intégrées à la réponse de chaque haut-parleur virtuel. C'est ce qui sort le son de la
// tête : une HRTF seule, anéchoïque, sonne souvent « dans le crâne ».
struct EarlyReflection { double az, el, delaySec, gain; };
static std::vector<EarlyReflection> shoeboxReflections(double az, double el, double dist) {
    // pièce 6,6 x 6 x 2,7 m ; auditeur assis à 1,2 m, un peu en arrière du centre
    const double xf = 3.6, xb = -3.0, yl = 3.0, yr = -3.0, zf = -1.2, zc = 1.5;   // murs relatifs à l'auditeur
    const Vec3 u = dirVec(az, el);
    dist = std::clamp(dist, 0.3, 5.0);
    Vec3 S{ u.x * dist, u.y * dist, u.z * dist };
    S.x = std::clamp(S.x, xb + 0.2, xf - 0.2); S.y = std::clamp(S.y, yr + 0.2, yl - 0.2); S.z = std::clamp(S.z, zf + 0.2, zc - 0.2);
    const double d0 = std::sqrt(S.x * S.x + S.y * S.y + S.z * S.z);
    const Vec3 img[6] = { { 2 * xf - S.x, S.y, S.z }, { 2 * xb - S.x, S.y, S.z }, { S.x, 2 * yl - S.y, S.z },
                          { S.x, 2 * yr - S.y, S.z }, { S.x, S.y, 2 * zf - S.z }, { S.x, S.y, 2 * zc - S.z } };
    const double refl[6] = { 0.55, 0.6, 0.6, 0.6, 0.45, 0.5 };   // rideaux/canapé, murs, tapis, plafond
    std::vector<EarlyReflection> r;
    for (int k = 0; k < 6; ++k) {
        const Vec3& p = img[k];
        const double d = std::sqrt(p.x * p.x + p.y * p.y + p.z * p.z);
        const double raz = std::atan2(p.y, p.x) * 180 / kPi, rel = std::asin(std::clamp(p.z / d, -1.0, 1.0)) * 180 / kPi;
        r.push_back({ raz, rel, (d - d0) / 343.0, refl[k] * d0 / d });
    }
    return r;
}

class BinauralRenderer : public Renderer {
public:
    bool init(const std::vector<VirtualSource>& src, int inCh, double fs, const RenderOptions& opt, std::string& err) {
        in_ = inCh; src_ = src; opt_ = opt; fs_ = fs;
        for (size_t i = 0; i < src.size(); ++i) (src[i].lfe ? lfe_ : spatial_).push_back((int)i);
        // Source des réponses : fichier .sofa choisi, sinon HRTF KEMAR intégrée
        std::function<bool(double, double, std::vector<float>&, std::vector<float>&)> hrir;
#ifdef S3D_WITH_MYSOFA
        MYSOFA_EASY* easy = nullptr;
        float sofaR = 1.f;
#endif
        if (!opt.sofaPath.empty()) {
#ifdef S3D_WITH_MYSOFA
            int len = 0, e = 0;
            easy = mysofa_open(opt.sofaPath.c_str(), (float)fs, &len, &e);
            if (!easy) { err = "Impossible d'ouvrir le fichier SOFA (code " + std::to_string(e) + ")"; return false; }
            const float* sp = easy->hrtf->SourcePosition.values;
            sofaR = std::sqrt(sp[0] * sp[0] + sp[1] * sp[1] + sp[2] * sp[2]);
            sofaLen_ = len;
            hrir = [&, len](double az, double el, std::vector<float>& L, std::vector<float>& R) {
                const Vec3 p = dirVec(az, el);
                L.assign(len, 0.f); R.assign(len, 0.f);
                float dl = 0, dr = 0;
                mysofa_getfilter_float(easy, (float)(p.x * sofaR), (float)(p.y * sofaR), (float)(p.z * sofaR), L.data(), R.data(), &dl, &dr);
                const int tail = std::max(lastAbove(L, 3e-4f), lastAbove(R, 3e-4f)) + 1;
                L.resize(tail); R.resize(tail);
                L.insert(L.begin(), (size_t)std::max(0L, std::lround(dl * fs)), 0.f);
                R.insert(R.begin(), (size_t)std::max(0L, std::lround(dr * fs)), 0.f);
                return true;
            };
            hrtfName_ = "SOFA";
#else
            err = "Ce binaire a ete compile sans libmysofa : choisissez l'HRTF integree (aucun fichier .sofa)";
            return false;
#endif
        } else {
            hrir = [fs](double az, double el, std::vector<float>& L, std::vector<float>& R) {
                return builtinHrir(az, el, fs, L, R);
            };
            sofaLen_ = 0;
            hrtfName_ = "KEMAR integree";
        }
        // Réponse binaurale de chaque haut-parleur virtuel : direct + réflexions précoces
        const double early = std::clamp(opt.room / 0.15, 0.0, 1.5);
        std::vector<std::vector<float>> hl, hr;
        std::vector<float> L, R, rl, rr;
        bool ok = true;
        // Effet 8D : couronne fixe de kRing haut-parleurs virtuels (tous les 15°, à 2,5 m) ; les
        // sources y sont réparties à un angle qui tourne. Sinon : un haut-parleur virtuel par source.
        rotate_ = opt.rotatePeriodSec > 0;
        std::vector<VirtualSource> dirs;
        if (rotate_) {
            for (int r = 0; r < kRing; ++r) {
                VirtualSource v; v.az = r * 360.0 / kRing; v.el = 0; v.dist = kDefaultSpeakerDist;
                dirs.push_back(v);
            }
            rotStep_ = 2 * kPi / (opt.rotatePeriodSec * fs);   // radians par échantillon
        } else {
            for (int i : spatial_) dirs.push_back(src[i]);
        }
        for (const auto& d : dirs) {
            if (!hrir(d.az, d.el, L, R)) { ok = false; break; }
            if (early > 0) {
                double e2 = 1;
                const auto refl = shoeboxReflections(d.az, d.el, d.dist);
                size_t need = L.size();
                for (auto& r : refl) need = std::max(need, L.size() + (size_t)std::lround(r.delaySec * fs) + 1);
                L.resize(need, 0.f); R.resize(need, 0.f);
                for (auto& r : refl) {
                    if (!hrir(r.az, r.el, rl, rr)) continue;
                    const double g = r.gain * early;
                    e2 += g * g;
                    // matériaux : un peu d'aigu absorbé à chaque réflexion (passe-bas 1 pôle ~7 kHz)
                    const float a = (float)std::exp(-2 * kPi * 7000.0 / fs);
                    float yl = 0, yr = 0;
                    const size_t off = (size_t)std::lround(r.delaySec * fs);
                    for (size_t n = 0; n < rl.size() && off + n < need; ++n) {
                        yl = (1 - a) * rl[n] + a * yl; yr = (1 - a) * rr[n] + a * yr;
                        L[off + n] += (float)g * yl; R[off + n] += (float)g * yr;
                    }
                }
                // même sonie qu'en anéchoïque
                const float norm = (float)(1.0 / std::sqrt(e2));
                for (auto& v : L) v *= norm;
                for (auto& v : R) v *= norm;
            }
            // distance : niveau en 1/r par rapport à 2,5 m (borné à ±6 dB) ; la part de pièce, elle,
            // augmente naturellement avec l'éloignement (sources images)
            const float gd = (float)std::clamp(kDefaultSpeakerDist / std::max(0.1, d.dist), 0.5, 2.0);
            for (auto& v : L) v *= gd;
            for (auto& v : R) v *= gd;
            hl.push_back(L); hr.push_back(R);
        }
#ifdef S3D_WITH_MYSOFA
        if (easy) mysofa_close(easy);
#endif
        if (ok) {
            conv_.init(hl, hr, 128);   // blocs de 128 : 2,7 ms à 48 kHz
            const int B = conv_.block();
            // tout est alloué ici : rien dans le fil audio
            vin_.assign((size_t)spatial_.size() * B, 0.f);
            if (rotate_) {
                ring_.assign((size_t)kRing * B, 0.f);
                vptr_.resize(kRing);
                for (int r = 0; r < kRing; ++r) vptr_[r] = &ring_[(size_t)r * B];
                for (int i : spatial_) baseAz_.push_back(src[i].az * kPi / 180.0);
            } else {
                vptr_.resize(spatial_.size());
                for (size_t k = 0; k < spatial_.size(); ++k) vptr_[k] = &vin_[k * B];
            }
            lfeBlk_.assign(B, 0.f); monoBlk_.assign(B, 0.f);
            prevOut_.assign((size_t)B * 2, 0.f);               // latence d'un bloc
            blockOut_.assign((size_t)B * 2, 0.f);
            fill_ = 0;
            for (int i : spatial_) taps_.push_back(tapsOf(src[i]));
            for (int i : lfe_) lfeTaps_.push_back(tapsOf(src[i]));
            useSofa_ = true;
            irLen_ = hl.empty() ? 0 : (int)hl[0].size();
        } else {
            // repli : modèle paramétrique de tête sphérique (données intégrées illisibles), sans 8D
            rotate_ = false;
            for (int i : spatial_) {
                const Vec3 p = dirVec(src[i].az, src[i].el);
                ParamEar l, r;
                l.init(fs, p, true, src[i].az, src[i].el);
                r.init(fs, p, false, src[i].az, src[i].el);
                param_.push_back({ l, r });
            }
            hrtfName_.clear();
        }
        room_.init(fs);
        return true;
    }
    int inChannels() const override { return in_; }
    int outChannels() const override { return 2; }
    void process(const float* in, float* out, size_t frames) override {
        if (!useSofa_) { renderDirect(in, out, frames); return; }
        // Réponses mesurées : entrée rangée directement par source dans le bloc en cours ; la sortie
        // est celle du bloc précédent (latence d'exactement un bloc), sans file ni allocation.
        const size_t B = (size_t)conv_.block();
        size_t done = 0;
        while (done < frames) {
            const size_t n = std::min(frames - done, B - fill_);
            const float* x = in + done * in_;
            for (size_t k = 0; k < taps_.size(); ++k) gather(taps_[k], x, n, &vin_[k * B + fill_]);
            if (!lfeTaps_.empty()) {
                std::fill(&lfeBlk_[fill_], &lfeBlk_[fill_] + n, 0.f);
                for (auto& t : lfeTaps_) gatherAdd(t, x, n, &lfeBlk_[fill_]);
            }
            std::memcpy(out + done * 2, &prevOut_[fill_ * 2], sizeof(float) * n * 2);
            fill_ += n; done += n;
            if (fill_ == B) { renderBlock(); fill_ = 0; }
        }
    }
    void renderBlock() {
        const int B = conv_.block();
        std::fill(blockOut_.begin(), blockOut_.end(), 0.f);
        if (rotate_) panOnRing();
        conv_.processBlock(vptr_.data(), blockOut_.data());
        // LFE vers les deux oreilles
        const float g = (float)opt_.lfeToMains;
        if (!lfeTaps_.empty())
            for (int n = 0; n < B; ++n) { blockOut_[2 * n] += g * lfeBlk_[n]; blockOut_[2 * n + 1] += g * lfeBlk_[n]; }
        // envoi mono vers la pièce virtuelle
        if (opt_.room > 0 && !spatial_.empty()) {
            const float sn = 1.f / std::sqrt((float)spatial_.size());
            std::fill(monoBlk_.begin(), monoBlk_.end(), 0.f);
            for (size_t k = 0; k < spatial_.size(); ++k) {
                const float* v = &vin_[k * B];
                for (int n = 0; n < B; ++n) monoBlk_[n] += v[n];
            }
            for (auto& m : monoBlk_) m *= sn;
            room_.process(monoBlk_.data(), blockOut_.data(), B, (float)opt_.room);
        }
        prevOut_.swap(blockOut_);
    }
    void renderDirect(const float* in, float* out, size_t frames) {
        std::fill(out, out + frames * 2, 0.f);
        v_.resize(frames); mono_.assign(frames, 0.f);
        for (size_t k = 0; k < spatial_.size(); ++k) {
            mixVirtual(src_[spatial_[k]], in, frames);
            for (size_t n = 0; n < frames; ++n) mono_[n] += v_[n];
            auto& e = param_[k];
            for (size_t n = 0; n < frames; ++n) {
                out[2 * n] += e.first.tick(v_[n]);
                out[2 * n + 1] += e.second.tick(v_[n]);
            }
        }
        addLfeAndRoom(in, out, frames);
    }
    // Repli paramétrique : LFE vers les deux oreilles + envoi mono (déjà dans mono_) vers la pièce
    void addLfeAndRoom(const float* in, float* out, size_t frames) {
        v_.resize(frames);
        for (int i : lfe_) {
            mixVirtual(src_[i], in, frames);
            const float g = (float)opt_.lfeToMains;
            for (size_t n = 0; n < frames; ++n) { out[2 * n] += g * v_[n]; out[2 * n + 1] += g * v_[n]; }
        }
        const float sendNorm = spatial_.empty() ? 0.f : 1.f / std::sqrt((float)spatial_.size());
        for (auto& m : mono_) m *= sendNorm;
        room_.process(mono_.data(), out, frames, (float)opt_.room);
    }
    int latencyFrames() const override { return useSofa_ ? conv_.block() : 0; }
    std::string describe() const override {
        std::ostringstream ss;
        ss << "Rendu casque binaural (" << (useSofa_ ? "HRTF mesuree " + hrtfName_ + ", reponse " + std::to_string(irLen_) + " points avec reflexions precoces, latence " + std::to_string(conv_.block()) + " ech." : std::string("HRTF parametrique tete spherique"))
           << ", piece " << (int)std::lround(opt_.room * 100) << " %"
           << (rotate_ ? ", effet 8D : la scene tourne, un tour en " + std::to_string((int)std::lround(opt_.rotatePeriodSec)) + " s" : std::string())
           << ")\n";
        for (int i : spatial_) {
            char b[96]; snprintf(b, sizeof b, "  %-18s -> source virtuelle az %4.0f el %3.0f\n", src_[i].label.c_str(), src_[i].az, src_[i].el);
            ss << b;
        }
        for (int i : lfe_) ss << "  " << src_[i].label << " -> deux oreilles " << fmtDb(opt_.lfeToMains) << "\n";
        return ss.str();
    }
private:
    // Effet 8D : chaque source est répartie à puissance constante entre les deux points de la
    // couronne qui encadrent son angle. Gains calculés au début et à la fin du bloc (la scène n'y
    // tourne que d'environ 0,1°) puis glissés linéairement échantillon par échantillon : ni marche
    // d'escalier, ni clic, et deux sinus seulement par source et par bloc.
    void ringGains(double a, int& i0, float& g0, float& g1) const {
        a = std::fmod(a, 2 * kPi);
        if (a < 0) a += 2 * kPi;
        const double pos = a * kRing / (2 * kPi);
        i0 = std::min((int)pos, kRing - 1);
        const double f = (pos - i0) * (kPi / 2);
        g0 = (float)std::cos(f); g1 = (float)std::sin(f);
    }
    void panOnRing() {
        const int B = conv_.block();
        std::fill(ring_.begin(), ring_.end(), 0.f);
        const float invB = 1.f / (float)B;
        for (size_t k = 0; k < spatial_.size(); ++k) {
            const float* v = &vin_[k * B];
            // gains (sur toute la couronne, au plus 4 points non nuls) en début et en fin de bloc
            int s0, e0; float sg0, sg1, eg0, eg1;
            ringGains(baseAz_[k] + rot_, s0, sg0, sg1);
            ringGains(baseAz_[k] + rot_ + B * rotStep_, e0, eg0, eg1);
            const int pts[4] = { s0, (s0 + 1) % kRing, e0, (e0 + 1) % kRing };
            for (int q = 0; q < 4; ++q) {
                bool dup = false;
                for (int r = 0; r < q; ++r) dup |= pts[r] == pts[q];
                if (dup) continue;
                const int p = pts[q];
                const float gs = (p == s0 ? sg0 : 0.f) + (p == (s0 + 1) % kRing ? sg1 : 0.f);
                const float ge = (p == e0 ? eg0 : 0.f) + (p == (e0 + 1) % kRing ? eg1 : 0.f);
                if (gs == 0.f && ge == 0.f) continue;
                float* dst = &ring_[(size_t)p * B];
                const float dg = (ge - gs) * invB;
                for (int n = 0; n < B; ++n) dst[n] += (gs + dg * (float)(n + 1)) * v[n];
            }
        }
        rot_ = std::fmod(rot_ + B * rotStep_, 2 * kPi);
    }
    // canaux d'entrée (et poids) qui alimentent une source virtuelle : 1 pour un canal, 4 à 9 en Ambisonique
    using Taps = std::vector<std::pair<int, float>>;
    Taps tapsOf(const VirtualSource& s) const {
        Taps t;
        for (int c = 0; c < in_; ++c) if (s.w[c] != 0.f) t.push_back({ c, s.w[c] });
        return t;
    }
    void gather(const Taps& t, const float* x, size_t n, float* dst) const {
        if (t.size() == 1 && t[0].second == 1.f) {          // cas courant : un canal tel quel
            const int c = t[0].first;
            for (size_t i = 0; i < n; ++i) dst[i] = x[i * in_ + c];
            return;
        }
        std::fill(dst, dst + n, 0.f);
        gatherAdd(t, x, n, dst);
    }
    void gatherAdd(const Taps& t, const float* x, size_t n, float* dst) const {
        for (auto& [c, w] : t)
            for (size_t i = 0; i < n; ++i) dst[i] += w * x[i * in_ + c];
    }
    void mixVirtual(const VirtualSource& s, const float* in, size_t frames) {
        std::fill(v_.begin(), v_.end(), 0.f);
        for (int c = 0; c < in_; ++c) {
            const float w = s.w[c];
            if (w == 0.f) continue;
            for (size_t n = 0; n < frames; ++n) v_[n] += w * in[n * in_ + c];
        }
    }
    int in_ = 0; double fs_ = 48000;
    std::vector<VirtualSource> src_;
    RenderOptions opt_;
    std::vector<int> spatial_, lfe_;
    std::vector<std::pair<ParamEar, ParamEar>> param_;
    PartitionedConvolver conv_;
    std::vector<Taps> taps_, lfeTaps_;
    std::vector<float> vin_, lfeBlk_, monoBlk_, prevOut_, blockOut_;
    std::vector<const float*> vptr_;
    size_t fill_ = 0;
    // effet 8D
    static constexpr int kRing = 24;
    bool rotate_ = false;
    double rot_ = 0, rotStep_ = 0;
    std::vector<double> baseAz_;
    std::vector<float> ring_;
    bool useSofa_ = false;        // convolution de réponses mesurées (KEMAR intégrée ou .sofa)
    int sofaLen_ = 0, irLen_ = 0;
    std::string hrtfName_;
    RoomReverb room_;
    std::vector<float> v_, mono_;          // repli paramétrique
};

// Rendu normal : le cœur Rust place les sources (HRTF KEMAR, VBAP, distance).
// Le C++ reste pour un fichier SOFA, l’effet 8D et l’étalement, absents du crate.
class RustRenderer : public Renderer {
public:
    bool init(const std::vector<VirtualSource>& src, int inCh, const Layout& out, double fs,
              const RenderOptions& opt, std::string& err) {
        if (inCh <= 0 || inCh > 16) { err = "Nombre de canaux d'entree hors limites"; return false; }
        in_ = inCh;
        outLay_ = out;
        opt_ = opt;
        headphones_ = out.headphones;
        src_ = src;
        spatial_.clear();
        lfe_.clear();
        for (int i = 0; i < (int)src.size(); ++i) (src[i].lfe ? lfe_ : spatial_).push_back(i);
        if ((int)spatial_.size() > 16) { err = "Trop de sources pour le moteur Rust"; return false; }

        std::vector<S3dSpeaker> speakers;
        std::vector<S3dPose> poses;
        for (int i : spatial_) {
            S3dPose p{};
            p.azimuth_deg = (float)src[i].az;
            p.elevation_deg = (float)src[i].el;
            p.distance_m = (float)src[i].dist;
            p.gain = 1.f;
            poses.push_back(p);
        }
        if (!headphones_) {
            for (const auto& sp : out.speakers) {
                S3dSpeaker s{};
                s.azimuth_deg = (float)sp.az;
                s.elevation_deg = (float)sp.el;
                s.lfe = sp.lfe ? 1 : 0;
                speakers.push_back(s);
            }
            if (speakers.empty()) { err = "Disposition de sortie vide"; return false; }
        }
        if (spatial_.empty()) {
            // Aucune source spatiale : le moteur n’est pas requis, seul le LFE est recopié.
            outCh_ = headphones_ ? 2 : (int)out.speakers.size();
        } else {
            eng_ = s3d_engine_create((float)fs, (uint32_t)spatial_.size(), headphones_ ? 1u : 0u,
                                     speakers.empty() ? nullptr : speakers.data(), (uint32_t)speakers.size(),
                                     poses.data(), (uint32_t)poses.size());
            if (!eng_) { err = "Moteur Rust refuse la configuration"; return false; }
            outCh_ = (int)s3d_engine_out_channels(eng_);
        }
        mix_.assign((size_t)kChunk * std::max<size_t>(spatial_.size(), 1), 0.f);
        mono_.assign(kChunk, 0.f);
        lfeBuf_.assign(kChunk, 0.f);
        room_.init(fs);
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
    int latencyFrames() const override { return 0; }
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
               << (int)std::lround(opt_.room * 100) << " %)\n";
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
    static constexpr int kChunk = 4096;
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

    void renderChunk(const float* in, float* out, size_t frames) {
        std::fill(out, out + frames * (size_t)outCh_, 0.f);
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
    bool headphones_ = false;
    Layout outLay_;
    RenderOptions opt_;
    std::vector<VirtualSource> src_;
    std::vector<int> spatial_, lfe_;
    S3dEngine* eng_ = nullptr;
    std::vector<float> mix_, mono_;
    RoomReverb room_;
};

std::unique_ptr<Renderer> makeRenderer(const std::vector<VirtualSource>& src, int inCh, const Layout& out,
                                       double fs, const RenderOptions& opt, std::string& err) {
    const bool keepCpp = !opt.sofaPath.empty() || opt.rotatePeriodSec > 0 || opt.spreadDeg > 0;
    if (!keepCpp) {
        auto r = std::make_unique<RustRenderer>();
        if (!r->init(src, inCh, out, fs, opt, err)) return nullptr;
        return r;
    }
    if (out.headphones) {
        auto r = std::make_unique<BinauralRenderer>();
        if (!r->init(src, inCh, fs, opt, err)) return nullptr;
        return r;
    }
    if (out.speakers.empty()) { err = "Disposition de sortie vide"; return nullptr; }
    return std::make_unique<MatrixRenderer>(src, inCh, out, opt);
}

} // namespace s3d
