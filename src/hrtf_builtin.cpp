#include "hrtf_builtin.h"
#include "vbap.h"
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <mutex>

namespace s3d {

extern const unsigned char kHrtfKemar[];
extern const size_t kHrtfKemarSize;

namespace {
// Les 710 réponses restent en 16 bits dans l'exécutable : lues à la demande (aucune copie en
// mémoire, environ 3 Mo de RAM économisés par rapport à une table en flottants).
struct Table {
    bool ok = false;
    int count = 0, taps = 0;
    double fs = 48000;
    float scale = 1;
    const unsigned char* raw = nullptr;  // première direction : az, el (2 x int16) puis 2 x taps int16
    std::vector<float> az, el;
    std::vector<Vec3> dir;
    size_t stride() const { return 4 + 4 * (size_t)taps; }
    float at(int m, int ear, int n) const {
        const unsigned char* q = raw + (size_t)m * stride() + 4 + ((size_t)ear * taps + n) * 2;
        return (int16_t)(q[0] | (q[1] << 8)) * scale;
    }
};

uint32_t rd32(const unsigned char* p) { return p[0] | (p[1] << 8) | (p[2] << 16) | ((uint32_t)p[3] << 24); }
int16_t rd16(const unsigned char* p) { return (int16_t)(p[0] | (p[1] << 8)); }

const Table& table() {
    static Table t;
    static std::once_flag once;
    std::call_once(once, [] {
        const unsigned char* p = kHrtfKemar;
        if (kHrtfKemarSize < 24 || memcmp(p, "S3DH", 4) != 0 || rd32(p + 4) != 1) return;
        const int M = (int)rd32(p + 8), T = (int)rd32(p + 12);
        const double fs = rd32(p + 16);
        float scale; uint32_t sb = rd32(p + 20); memcpy(&scale, &sb, 4);
        if ((size_t)24 + (size_t)M * (4 + 4 * T) > kHrtfKemarSize) return;
        t.count = M; t.taps = T; t.fs = fs; t.scale = scale; t.raw = p + 24;
        t.az.resize(M); t.el.resize(M); t.dir.resize(M);
        for (int m = 0; m < M; ++m) {
            const unsigned char* q = t.raw + (size_t)m * t.stride();
            t.az[m] = rd16(q) / 10.f; t.el[m] = rd16(q + 2) / 10.f;
            t.dir[m] = dirVec(t.az[m], t.el[m]);
        }
        t.ok = true;
    });
    return t;
}

double dot(const Vec3& a, const Vec3& b) { return a.x * b.x + a.y * b.y + a.z * b.z; }
Vec3 cross(const Vec3& a, const Vec3& b) { return { a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x }; }

// Début de la réponse, à la fraction d'échantillon près : franchissement de 10 % de la crête,
// interpolé entre les deux échantillons qui l'encadrent.
double onsetOf(const Table& t, int m, int ear) {
    const int T = t.taps;
    float pk = 0;
    for (int n = 0; n < T; ++n) pk = std::max(pk, std::fabs(t.at(m, ear, n)));
    const float thr = 0.1f * pk;
    for (int n = 0; n < T; ++n) {
        const float b = std::fabs(t.at(m, ear, n));
        if (b < thr) continue;
        if (n == 0) return 0;
        const float a = std::fabs(t.at(m, ear, n - 1));
        return n - 1 + (b > a ? (thr - a) / (b - a) : 1.0);
    }
    return 0;
}

// Retard fractionnaire par sinc fenêtrée (Kaiser, 2 x 16 points) : exact pour un retard entier,
// plat à ±0,1 dB jusqu'à 20 kHz pour un retard fractionnaire.
double besselI0(double x) {
    double sum = 1, term = 1;
    for (int k = 1; k < 40; ++k) { term *= (x / (2 * k)) * (x / (2 * k)); sum += term; if (term < 1e-12 * sum) break; }
    return sum;
}
void addShifted(const Table& t, int m, int ear, double shift, float w, std::vector<float>& acc) {
    const int T = t.taps;
    const double ri = std::round(shift);
    if (std::fabs(shift - ri) < 1e-4) {                     // retard entier : simple décalage
        const int s = (int)ri;
        for (int n = 0; n < T; ++n) { const int src = n - s; if (src >= 0 && src < T) acc[n] += w * t.at(m, ear, src); }
        return;
    }
    constexpr int H = 16;
    constexpr double beta = 8.0;
    static const double i0b = besselI0(beta);
    const int si = (int)std::floor(shift);
    const double fr = shift - si;                           // 0 < fr < 1
    double h[2 * H];
    for (int k = 0; k < 2 * H; ++k) {                       // noyau pour la partie fractionnaire
        const double d = (k - (H - 1)) - fr;                // y[n] = Σ x[n - si - (k - (H-1))] · h[k]
        const double sinc = std::sin(3.14159265358979 * d) / (3.14159265358979 * d);
        const double r = d / H;
        h[k] = std::fabs(r) >= 1 ? 0 : sinc * besselI0(beta * std::sqrt(1 - r * r)) / i0b;
    }
    for (int n = 0; n < T; ++n) {
        double y = 0;
        for (int k = 0; k < 2 * H; ++k) {
            const int src = n - si - (k - (H - 1));
            if (src >= 0 && src < T) y += h[k] * t.at(m, ear, src);
        }
        acc[n] += (float)(w * y);
    }
}
} // namespace

int builtinHrirCount() { return table().count; }

std::vector<float> resampleIr(const std::vector<float>& x, double fromHz, double toHz) {
    if (std::fabs(fromHz - toHz) < 0.5 || x.empty()) return x;
    const double r = toHz / fromHz;
    const size_t n = (size_t)std::ceil(x.size() * r);
    const double cut = std::min(1.0, r);                 // anti-repliement en descente
    const int half = 24;
    std::vector<float> y(n, 0.f);
    for (size_t i = 0; i < n; ++i) {
        const double t = i / r;                          // position dans x
        const long c = (long)std::floor(t);
        double acc = 0;
        for (long k = c - half + 1; k <= c + half; ++k) {
            if (k < 0 || k >= (long)x.size()) continue;
            const double d = t - k, a = d * cut;
            const double s = std::fabs(a) < 1e-9 ? 1.0 : std::sin(3.14159265358979 * a) / (3.14159265358979 * a);
            const double w = std::fabs(d) >= half ? 0.0 : 0.5 * (1 + std::cos(3.14159265358979 * d / half));
            acc += x[k] * s * w * cut;
        }
        y[i] = (float)acc;
    }
    // une réponse impulsionnelle conserve son gain en amplitude : compenser le pas temporel
    for (auto& v : y) v *= (float)(1.0 / r);
    return y;
}

// Réponse pour une direction quelconque :
//  1. les trois mesures qui ENTOURENT la direction (triangle sphérique), pondérées par leurs
//     coordonnées barycentriques (comme VBAP) : la direction voulue est exactement reproduite ;
//  2. chaque réponse est recalée à la fraction d'échantillon sur le début interpolé (retard
//     entre oreilles continu, au lieu d'être arrondi à 21 µs) avant d'être mélangée, sinon le
//     mélange creuserait des filtres en peigne.
bool builtinHrir(double az, double el, double fs, std::vector<float>& L, std::vector<float>& R, double* gotAz, double* gotEl) {
    const Table& t = table();
    if (!t.ok) return false;
    const Vec3 v = dirVec(az, el);
    // les K mesures les plus proches
    constexpr int K = 12;
    int idx[K]; double dt[K];
    for (int k = 0; k < K; ++k) { idx[k] = 0; dt[k] = -2; }
    for (int m = 0; m < t.count; ++m) {
        const double d = dot(v, t.dir[m]);
        for (int k = 0; k < K; ++k)
            if (d > dt[k]) {
                for (int q = K - 1; q > k; --q) { dt[q] = dt[q - 1]; idx[q] = idx[q - 1]; }
                dt[k] = d; idx[k] = m; break;
            }
    }
    int sel[3] = { idx[0], idx[0], idx[0] };
    double w[3] = { 1, 0, 0 };
    if (std::acos(std::clamp(dt[0], -1.0, 1.0)) > 1e-3) {      // pas une direction mesurée
        // plus petit triangle de mesures qui contient la direction (gains barycentriques ≥ 0)
        double best = 1e9;
        bool found = false;
        for (int a = 0; a < K; ++a)
            for (int b = a + 1; b < K; ++b)
                for (int c = b + 1; c < K; ++c) {
                    const Vec3 &A = t.dir[idx[a]], &B = t.dir[idx[b]], &C = t.dir[idx[c]];
                    const double det = dot(A, cross(B, C));
                    if (std::fabs(det) < 1e-9) continue;
                    const double g1 = dot(v, cross(B, C)) / det, g2 = dot(A, cross(v, C)) / det, g3 = dot(A, cross(B, v)) / det;
                    if (g1 < -1e-9 || g2 < -1e-9 || g3 < -1e-9) continue;
                    const double size = 3 - dot(A, B) - dot(B, C) - dot(A, C);   // triangle le plus serré
                    if (size >= best) continue;
                    best = size; found = true;
                    const double gs = g1 + g2 + g3;
                    sel[0] = idx[a]; sel[1] = idx[b]; sel[2] = idx[c];
                    w[0] = g1 / gs; w[1] = g2 / gs; w[2] = g3 / gs;
                }
        if (!found) {                                       // hors de la zone mesurée (sous -40°) :
            double ws = 0;                                  // inverse de l'écart angulaire
            for (int k = 0; k < 3; ++k) {
                sel[k] = idx[k];
                w[k] = 1.0 / std::max(1e-6, std::acos(std::clamp(dt[k], -1.0, 1.0)));
                ws += w[k];
            }
            for (double& x : w) x /= ws;
        }
    }
    const int T = t.taps;
    std::vector<float> acc[2] = { std::vector<float>(T, 0.f), std::vector<float>(T, 0.f) };
    for (int e = 0; e < 2; ++e) {
        double on[3], target = 0;
        for (int k = 0; k < 3; ++k) { on[k] = w[k] > 1e-9 ? onsetOf(t, sel[k], e) : 0; target += w[k] * on[k]; }
        for (int k = 0; k < 3; ++k)
            if (w[k] > 1e-9) addShifted(t, sel[k], e, target - on[k], (float)w[k], acc[e]);
    }
    L = std::move(acc[0]); R = std::move(acc[1]);
    if (std::fabs(fs - t.fs) >= 0.5) { L = resampleIr(L, t.fs, fs); R = resampleIr(R, t.fs, fs); }
    const int main = (int)(std::max_element(w, w + 3) - w);
    if (gotAz) *gotAz = t.az[sel[main]];
    if (gotEl) *gotEl = t.el[sel[main]];
    return true;
}

} // namespace s3d
