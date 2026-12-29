#include "dsp.h"
#include "rust_host.h"
#if defined(__SSE__) || defined(_M_X64) || defined(_M_IX86) || defined(__x86_64__)
#include <xmmintrin.h>
#endif

namespace s3d {

void enableFlushToZero() {
#if defined(__SSE__) || defined(_M_X64) || defined(_M_IX86) || defined(__x86_64__)
    _mm_setcsr(_mm_getcsr() | 0x8040);
#endif
}

void RoomReverb::init(double, double, double) {}
void RoomReverb::process(const float*, float*, size_t, float) {}

Limiter::~Limiter() { if (h_) s3d_lim_destroy(h_); }
void Limiter::init(double fs, int channels, float thr, double, double) {
    if (h_) s3d_lim_destroy(h_);
    h_ = s3d_lim_create(fs, channels, thr);
}
void Limiter::process(float* x, size_t frames) { if (h_) s3d_lim_process(h_, x, (uint32_t)frames); }
float Limiter::reductionDb() const { return h_ ? s3d_lim_reduction(h_) : 0.f; }
int Limiter::latencyFrames() const { return h_ ? s3d_lim_latency(h_) : 0; }

DistanceAligner::~DistanceAligner() { if (h_) s3d_align_destroy(h_); }
void DistanceAligner::init(int channels, double fs, double) {
    if (h_) s3d_align_destroy(h_);
    ch_ = channels;
    h_ = s3d_align_create(channels, fs);
    active_ = false;
}
void DistanceAligner::setTargets(const std::vector<double>& delaySec, const std::vector<double>& gain) {
    if (!h_) return;
    s3d_align_set(h_, delaySec.data(), gain.data(), (uint32_t)delaySec.size());
    active_ = true;
}
void DistanceAligner::process(float* io, size_t frames) {
    if (h_) s3d_align_process(h_, io, (uint32_t)frames, ch_);
}

} // namespace s3d
