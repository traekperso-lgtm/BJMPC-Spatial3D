// Pont C vers le cœur Rust (spatial3d-core).
#pragma once
#include <cstdint>

extern "C" {

struct S3dPose {
    float azimuth_deg;
    float elevation_deg;
    float distance_m;
    float gain;
};

struct S3dSpeaker {
    float azimuth_deg;
    float elevation_deg;
    uint8_t lfe;
};

struct S3dEngine;

S3dEngine* s3d_engine_create(float sample_rate, uint32_t input_channels, uint32_t headphones,
                             const S3dSpeaker* speakers, uint32_t speaker_count,
                             const S3dPose* poses, uint32_t pose_count);
void s3d_engine_destroy(S3dEngine* engine);
uint32_t s3d_engine_out_channels(const S3dEngine* engine);
int s3d_engine_process(S3dEngine* engine, const float* input, float* output, uint32_t frames);
int s3d_engine_set_poses(S3dEngine* engine, const S3dPose* poses, uint32_t pose_count);
int s3d_speaker_gains(const S3dSpeaker* speakers, uint32_t speaker_count,
                      float azimuth_deg, float elevation_deg, float* gains_out);

}
