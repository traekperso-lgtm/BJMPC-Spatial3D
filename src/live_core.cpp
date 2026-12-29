#include "live_core.h"
#include "rust_host.h"
#include <algorithm>

namespace s3d {

SpscRing::~SpscRing() { if (h_) s3d_ring_destroy(h_); }
void SpscRing::init(size_t capacityFloats) {
    if (h_) s3d_ring_destroy(h_);
    h_ = s3d_ring_create((uint32_t)capacityFloats);
}
size_t SpscRing::push(const float* x, size_t n, size_t channels) {
    return h_ ? s3d_ring_push(h_, x, (uint32_t)n, (uint32_t)channels) : 0;
}
size_t SpscRing::pop(float* dst, size_t max) { return h_ ? s3d_ring_pop(h_, dst, (uint32_t)max) : 0; }
size_t SpscRing::available() const { return h_ ? s3d_ring_available(h_) : 0; }

AdaptiveResampler::~AdaptiveResampler() { if (h_) s3d_rs_destroy(h_); }
void AdaptiveResampler::init(int channels, size_t) {
    if (h_) s3d_rs_destroy(h_);
    ch_ = channels;
    h_ = s3d_rs_create(channels);
}
void AdaptiveResampler::setNominalRatio(double ratio) { if (h_) s3d_rs_ratio(h_, ratio); }
void AdaptiveResampler::push(const std::vector<float>& x) { push(x.data(), x.size() / (size_t)std::max(ch_, 1)); }
void AdaptiveResampler::push(const float* x, size_t frames) { if (h_) s3d_rs_push(h_, x, (uint32_t)frames, (uint32_t)ch_); }
double AdaptiveResampler::available() const { return h_ ? s3d_rs_available(h_) : 0; }
size_t AdaptiveResampler::pull(float* out, size_t frames, double ratio) {
    return h_ ? s3d_rs_pull(h_, out, (uint32_t)frames, (uint32_t)ch_, ratio) : 0;
}
void AdaptiveResampler::dropOldest(double) {}
void AdaptiveResampler::reset() { if (h_) s3d_rs_reset(h_); }

DriftController::~DriftController() { if (h_) s3d_drift_destroy(h_); }
void DriftController::init(double inRate, double outRate, double marginMs, double) {
    if (h_) s3d_drift_destroy(h_);
    h_ = s3d_drift_create(inRate, outRate, marginMs);
}
double DriftController::update(double residual, size_t frames) { return h_ ? s3d_drift_update(h_, residual, (uint32_t)frames) : 1; }
void DriftController::onUnderrun() { if (h_) s3d_drift_underrun(h_); }
double DriftController::ratio() const { return h_ ? s3d_drift_ratio(h_) : 1; }
double DriftController::ppm() const { return h_ ? s3d_drift_ppm(h_) : 0; }
double DriftController::driftPpm() const { return h_ ? s3d_drift_est(h_) : 0; }
double DriftController::marginFrames() const { return h_ ? s3d_drift_margin_frames(h_) : 0; }
double DriftController::primeFrames() const { return marginFrames() * 2; }
double DriftController::marginMs() const { return h_ ? s3d_drift_margin_ms(h_) : 0; }
double DriftController::lowMs() const { return h_ ? s3d_drift_low_ms(h_) : 0; }

LiveInputStage::~LiveInputStage() { if (h_) s3d_stage_destroy(h_); }
void LiveInputStage::init(int channels, double inRate, double outRate, int marginMs) {
    if (h_) s3d_stage_destroy(h_);
    ch_ = std::max(channels, 1);
    h_ = s3d_stage_create(channels, inRate, outRate, marginMs);
    dc_.init(inRate, outRate, marginMs, 200);
}
void LiveInputStage::feed(const std::vector<float>& x) {
    feed(x.data(), x.size() / (size_t)std::max(ch_, 1));
}
void LiveInputStage::feed(const float* x, size_t frames) { if (h_) s3d_stage_feed(h_, x, (uint32_t)frames); }
void LiveInputStage::produce(float* out, size_t frames, bool idle) { if (h_) s3d_stage_produce(h_, out, (uint32_t)frames, idle ? 1 : 0); }
int LiveInputStage::underruns() const { return h_ ? s3d_stage_underruns(h_) : 0; }
int LiveInputStage::drops() const { return h_ ? s3d_stage_drops(h_) : 0; }

} // namespace s3d
