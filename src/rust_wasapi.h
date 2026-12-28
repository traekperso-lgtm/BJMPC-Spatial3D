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

#ifdef __cplusplus
}
#endif
