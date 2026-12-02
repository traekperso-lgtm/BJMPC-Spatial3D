#include "convolver.h"
#include <algorithm>
#include <cmath>
#include <cstring>

namespace s3d {

static constexpr double kPi = 3.14159265358979323846;

void Fft::init(int n) {
    n_ = n;
    twr_.assign(n > 1 ? n - 1 : 1, 0.f); twi_.assign(twr_.size(), 0.f); twiInv_.assign(twr_.size(), 0.f);
    // étage « half » : w_j = exp(-i·π·j/half), j < half, rangés à partir de l'indice half - 1
    for (int half = 1; half < n; half <<= 1)
        for (int j = 0; j < half; ++j) {
            const double a = -kPi * j / half;
            twr_[half - 1 + j] = (float)std::cos(a);
            twi_[half - 1 + j] = (float)std::sin(a);
            twiInv_[half - 1 + j] = -(float)std::sin(a);
        }
    int bits = 0; while ((1 << bits) < n) ++bits;
    swaps_.clear();
    for (int i = 0; i < n; ++i) {
        int r = 0; for (int b = 0; b < bits; ++b) if (i & (1 << b)) r |= 1 << (bits - 1 - b);
        if (i < r) swaps_.push_back({ i, r });
    }
}

void Fft::run(float* re, float* im, const float* twi) const {
    for (const auto& [a, b] : swaps_) { std::swap(re[a], re[b]); std::swap(im[a], im[b]); }
    // deux premiers étages sans multiplication (facteurs 1, puis 1 et ∓i)
    if (n_ >= 4) {
        const float s = twi[2];                       // -1 en directe, +1 en inverse
        for (int i = 0; i < n_; i += 4) {
            float* r = re + i; float* m = im + i;
            const float r0 = r[0] + r[1], i0 = m[0] + m[1], r1 = r[0] - r[1], i1 = m[0] - m[1];
            const float r2 = r[2] + r[3], i2 = m[2] + m[3], r3 = r[2] - r[3], i3 = m[2] - m[3];
            const float tr = -s * i3, ti = s * r3;    // (r3 + j·i3) × (j·s)
            r[0] = r0 + r2; m[0] = i0 + i2; r[2] = r0 - r2; m[2] = i0 - i2;
            r[1] = r1 + tr; m[1] = i1 + ti; r[3] = r1 - tr; m[3] = i1 - ti;
        }
    }
    for (int half = n_ >= 4 ? 4 : 1; half < n_; half <<= 1) {
        const float* wr = &twr_[half - 1];
        const float* wi = &twi[half - 1];
        for (int i = 0; i < n_; i += 2 * half) {
            float* ar = re + i; float* ai = im + i;
            float* br = ar + half; float* bi = ai + half;
            for (int j = 0; j < half; ++j) {
                const float tr = br[j] * wr[j] - bi[j] * wi[j];
                const float ti = br[j] * wi[j] + bi[j] * wr[j];
                br[j] = ar[j] - tr; bi[j] = ai[j] - ti;
                ar[j] += tr; ai[j] += ti;
            }
        }
    }
}

void PartitionedConvolver::init(const std::vector<std::vector<float>>& hl, const std::vector<std::vector<float>>& hr, int block) {
    S_ = (int)hl.size(); B_ = block; M_ = 2 * block;
    size_t N = 1;
    for (auto& h : hl) N = std::max(N, h.size());
    for (auto& h : hr) N = std::max(N, h.size());
    P_ = (int)((N + B_ - 1) / B_);
    fft_.init(M_);
    H_.assign((size_t)S_ * P_ * 2 * M_, 0.f);
    // 1/2 : la séparation de deux sources partageant une FFT donne 2·X ; 1/M : FFT inverse non normalisée
    const float k = 0.5f / (float)M_;
    for (int s = 0; s < S_; ++s)
        for (int p = 0; p < P_; ++p) {
            float* re = spec(H_, s, p); float* im = re + M_;
            for (int n = 0; n < B_; ++n) {
                const size_t i = (size_t)p * B_ + n;
                re[n] = i < hl[s].size() ? hl[s][i] : 0.f;   // linéarité : FFT(hl + j·hr) = HL + j·HR
                im[n] = i < hr[s].size() ? hr[s][i] : 0.f;
            }
            fft_.forward(re, im);
            for (int n = 0; n < 2 * M_; ++n) re[n] *= k;
        }
    fdl_.assign((size_t)S_ * P_ * 2 * M_, 0.f);
    hist_.assign((size_t)S_ * M_, 0.f);
    zr_.assign(M_, 0.f); zi_.assign(M_, 0.f); yr_.assign(M_, 0.f); yi_.assign(M_, 0.f);
    pos_ = 0;
}

void PartitionedConvolver::processBlock(const float* const* in, float* outLR) {
    const int M = M_, B = B_;
    // 1. FFT des entrées, deux sources par FFT : z = a + j·b
    for (int s = 0; s < S_; s += 2) {
        const bool pair = s + 1 < S_;
        float* ha = &hist_[(size_t)s * M];
        std::memmove(ha, ha + B, sizeof(float) * B);               // fenêtre glissante (overlap-save)
        std::memcpy(ha + B, in[s], sizeof(float) * B);
        std::memcpy(zr_.data(), ha, sizeof(float) * M);
        if (pair) {
            float* hb = &hist_[(size_t)(s + 1) * M];
            std::memmove(hb, hb + B, sizeof(float) * B);
            std::memcpy(hb + B, in[s + 1], sizeof(float) * B);
            std::memcpy(zi_.data(), hb, sizeof(float) * M);
        } else {
            std::fill(zi_.begin(), zi_.end(), 0.f);
        }
        fft_.forward(zr_.data(), zi_.data());
        // séparation par symétrie : 2A = Z + conj(Z[M-k]), 2B = (Z - conj(Z[M-k])) / j
        float* ar = spec(fdl_, s, pos_); float* ai = ar + M;
        float* br = pair ? spec(fdl_, s + 1, pos_) : nullptr; float* bi = pair ? br + M : nullptr;
        const float* zr = zr_.data(); const float* zi = zi_.data();
        for (int k = 0; k < M; ++k) {
            const int mk = (M - k) & (M - 1);
            ar[k] = zr[k] + zr[mk]; ai[k] = zi[k] - zi[mk];
        }
        if (pair)
            for (int k = 0; k < M; ++k) {
                const int mk = (M - k) & (M - 1);
                br[k] = zi[k] + zi[mk]; bi[k] = zr[mk] - zr[k];
            }
    }
    // 2. somme sur les sources et les tranches : entrée retardée de p blocs × tranche p de la réponse
    float* yr = yr_.data(); float* yi = yi_.data();
    std::fill(yr, yr + M, 0.f); std::fill(yi, yi + M, 0.f);
    for (int s = 0; s < S_; ++s)
        for (int p = 0; p < P_; ++p) {
            const int slot = (pos_ - p + P_) % P_;
            const float* xr = spec(fdl_, s, slot); const float* xi = xr + M;
            const float* hr = spec(H_, s, p); const float* hi = hr + M;
            for (int k = 0; k < M; ++k) {
                yr[k] += xr[k] * hr[k] - xi[k] * hi[k];
                yi[k] += xr[k] * hi[k] + xi[k] * hr[k];
            }
        }
    // 3. une seule FFT inverse pour les deux oreilles
    fft_.inverse(yr, yi);
    for (int n = 0; n < B; ++n) {
        outLR[2 * n] += yr[B + n];
        outLR[2 * n + 1] += yi[B + n];
    }
    pos_ = (pos_ + 1) % P_;
}

} // namespace s3d
