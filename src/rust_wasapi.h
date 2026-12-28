// Pont C vers la chaîne WASAPI en Rust.
#pragma once
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum { S3D_WASAPI_ID = 128, S3D_WASAPI_NAME = 128 };

typedef struct S3dEndpoint {
    uint16_t id[S3D_WASAPI_ID];
    char name[S3D_WASAPI_NAME];
    uint8_t capture;
    uint8_t is_default;
    uint8_t headphones;
    int32_t mix_channels;
    int32_t mix_rate;
    uint32_t mix_mask;
    uint32_t physical_mask;
    int32_t form_factor;
} S3dEndpoint;

int32_t s3d_wasapi_list(uint8_t capture, S3dEndpoint* out, uint32_t cap);

typedef uint32_t (*S3dPullFn)(void* ctx, float* dst, uint32_t frames);
typedef uint8_t (*S3dStopFn)(void* ctx);
typedef void (*S3dSinkFn)(void* ctx, const float* data, uint32_t frames, uint8_t silent, uint8_t discontinuity);

int32_t s3d_wasapi_play(const uint16_t* id, uint32_t channels, uint32_t mask, uint32_t rate,
                        int32_t buffer_ms, uint8_t exclusive, uint8_t low_latency,
                        S3dPullFn pull, S3dStopFn stop, void* ctx,
                        char* err, uint32_t err_cap, char* mode, uint32_t mode_cap, int32_t* buffer_frames);

void* s3d_wasapi_capture_open(const uint16_t* id, int32_t buffer_ms, uint8_t low_latency, char* err, uint32_t err_cap);
void s3d_wasapi_capture_info(void* handle, int32_t* channels, int32_t* rate, uint32_t* mask, double* period_ms, char* mode, uint32_t mode_cap);
int32_t s3d_wasapi_capture_run(void* handle, S3dSinkFn sink, S3dStopFn stop, void* ctx, char* err, uint32_t err_cap);
void s3d_wasapi_capture_close(void* handle);

uint8_t s3d_process_loopback_available(void);
void* s3d_loopback_open(int32_t rate, char* err, uint32_t err_cap);
void s3d_loopback_info(void* handle, int32_t* channels, int32_t* rate, double* period_ms, char* mode, uint32_t mode_cap);
int32_t s3d_loopback_run(void* handle, S3dSinkFn sink, S3dStopFn stop, void* ctx, char* err, uint32_t err_cap);
void s3d_loopback_close(void* handle);

void* s3d_hush_new(void);
int32_t s3d_hush_start(void* handle, const uint16_t* journal, char* err, uint32_t err_cap);
void s3d_hush_stop(void* handle);
float s3d_hush_gain(void* handle);
void s3d_hush_free(void* handle);
void s3d_hush_restore(const uint16_t* journal);

void* s3d_volume_new(void);
int32_t s3d_volume_start(void* handle, const uint16_t* cable, const uint16_t* output, char* err, uint32_t err_cap);
void s3d_volume_stop(void* handle);
void s3d_volume_set_exclusive(void* handle, uint8_t on);
float s3d_volume_gain(void* handle);
uint8_t s3d_volume_muted(void* handle);
float s3d_volume_db(void* handle);
float s3d_volume_percent(void* handle);
uint8_t s3d_volume_digital(void* handle);
void s3d_volume_free(void* handle);

int32_t s3d_set_default_endpoint(const uint16_t* id, char* err, uint32_t err_cap);
int32_t s3d_set_endpoint_71(const uint16_t* id, uint8_t capture, int32_t rate, char* err, uint32_t err_cap);
void s3d_prepare_process_for_audio(void);

#ifdef __cplusplus
}
#endif
