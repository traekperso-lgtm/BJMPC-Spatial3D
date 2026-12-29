// Pont C vers le moteur audio Rust (spatial3d-engine).
#pragma once
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct S3dSource {
    float az, el, dist;
    uint8_t lfe;
    uint32_t weight_count;
    const float* weights;
} S3dSource;

typedef struct S3dOutSpeaker {
    int32_t id;
    float az, el, dist;
    uint8_t lfe;
} S3dOutSpeaker;

void* s3d_renderer_create(const S3dSource* sources, uint32_t source_count, uint32_t in_ch,
                          uint8_t headphones, const S3dOutSpeaker* speakers, uint32_t speaker_count,
                          float sample_rate, float room, float rotate_period, char* err, uint32_t err_cap);
void s3d_renderer_destroy(void* r);
void s3d_renderer_channels(const void* r, int32_t* input, int32_t* output);
void s3d_renderer_process(void* r, const float* input, float* output, uint32_t frames);
void s3d_renderer_describe(const void* r, char* out, uint32_t cap);
int32_t s3d_speaker_matrix(const S3dSource* sources, uint32_t source_count, uint32_t in_ch,
                           const S3dOutSpeaker* speakers, uint32_t speaker_count, float* out);

void* s3d_lim_create(double fs, int32_t channels, float thr);
void s3d_lim_destroy(void* p);
void s3d_lim_process(void* p, float* x, uint32_t frames);
int32_t s3d_lim_latency(const void* p);
float s3d_lim_reduction(const void* p);

void* s3d_align_create(int32_t channels, double fs);
void s3d_align_destroy(void* p);
void s3d_align_set(void* p, const double* delay, const double* gain, uint32_t n);
void s3d_align_process(void* p, float* io, uint32_t frames, int32_t channels);

void* s3d_ring_create(uint32_t capacity);
void s3d_ring_destroy(void* p);
uint32_t s3d_ring_push(void* p, const float* x, uint32_t n, uint32_t ch);
uint32_t s3d_ring_pop(void* p, float* dst, uint32_t max);
uint32_t s3d_ring_available(const void* p);

void* s3d_rs_create(int32_t channels);
void s3d_rs_destroy(void* p);
void s3d_rs_ratio(void* p, double ratio);
void s3d_rs_push(void* p, const float* x, uint32_t frames, uint32_t ch);
double s3d_rs_available(const void* p);
uint32_t s3d_rs_pull(void* p, float* out, uint32_t frames, uint32_t ch, double ratio);
void s3d_rs_reset(void* p);

void* s3d_drift_create(double in_rate, double out_rate, double margin_ms);
void s3d_drift_destroy(void* p);
double s3d_drift_update(void* p, double residual, uint32_t frames);
void s3d_drift_underrun(void* p);
double s3d_drift_ratio(const void* p);
double s3d_drift_ppm(const void* p);
double s3d_drift_est(const void* p);
double s3d_drift_margin_frames(const void* p);
double s3d_drift_margin_ms(const void* p);
double s3d_drift_low_ms(const void* p);

void* s3d_stage_create(int32_t ch, double in_rate, double out_rate, int32_t margin_ms);
void s3d_stage_destroy(void* p);
void s3d_stage_feed(void* p, const float* x, uint32_t frames);
void s3d_stage_produce(void* p, float* out, uint32_t frames, uint8_t idle);
int32_t s3d_stage_underruns(const void* p);
int32_t s3d_stage_drops(const void* p);

typedef struct S3dLiveConfig {
    const uint8_t* output_id;
    uint32_t output_id_len;
    int32_t sample_rate;
    uint8_t headphones;
    const S3dOutSpeaker* speakers;
    uint32_t speaker_count;
    const S3dSource* sources;
    uint32_t source_count;
    uint32_t in_ch;
    float room;
    uint8_t rotate;
    float gain;
    int32_t margin_ms;
    uint8_t exclusive;
    uint8_t low_latency;
    uint8_t follow_volume;
    const uint8_t* journal;
    uint32_t journal_len;
} S3dLiveConfig;

typedef struct S3dLiveStatus {
    uint8_t running, idle;
    double margin_ms, low_ms, drift_ppm;
    int32_t underruns, drops, capture_glitches;
    double capture_period_ms, processing_ms, output_buffer_ms, total_latency_ms;
    uint8_t follow_volume, windows_muted;
    double windows_volume_db, windows_volume_pct;
    uint8_t volume_digital;
    char error[256], warning[256], output_mode[128], capture_mode[128], plan[1024];
} S3dLiveStatus;

void* s3d_live_create(void);
void s3d_live_destroy(void* p);
int32_t s3d_live_start(void* p, const S3dLiveConfig* cfg, char* err, uint32_t err_cap);
void s3d_live_stop(void* p);
void s3d_live_gain(void* p, float gain);
void s3d_live_meters(void* p, float* input, float* output);
void s3d_live_status(void* p, S3dLiveStatus* out);
int32_t s3d_live_replace(void* p, uint8_t headphones, const S3dOutSpeaker* speakers, uint32_t speaker_count,
                         const S3dSource* sources, uint32_t source_count);

#ifdef __cplusplus
}
#endif
