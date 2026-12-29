#include "direct_capture.h"
#include "engine.h"
#include "rust_wasapi.h"

namespace s3d {

bool processLoopbackAvailable() { return s3d_process_loopback_available() != 0; }

struct ProcessLoopbackCapture::Impl {
    void* handle = nullptr;
    int ch = 2, rate = 48000;
    double periodMs = 10;
    std::string mode;
};

ProcessLoopbackCapture::ProcessLoopbackCapture() : d_(new Impl) {}
ProcessLoopbackCapture::~ProcessLoopbackCapture() {
    if (d_->handle) s3d_loopback_close(d_->handle);
    delete d_;
}
double ProcessLoopbackCapture::periodMs() const { return d_->periodMs; }
std::string ProcessLoopbackCapture::modeInfo() const { return d_->mode; }
int ProcessLoopbackCapture::channels() const { return d_->ch; }
int ProcessLoopbackCapture::rate() const { return d_->rate; }
uint32_t ProcessLoopbackCapture::mask() const { return 0x3; }

bool ProcessLoopbackCapture::open(int rate, std::string& err) {
    if (d_->handle) { s3d_loopback_close(d_->handle); d_->handle = nullptr; }
    char errBuf[256] = {};
    d_->handle = s3d_loopback_open(rate, errBuf, sizeof errBuf);
    if (!d_->handle) { err = errBuf; return false; }
    char mode[128] = {};
    s3d_loopback_info(d_->handle, &d_->ch, &d_->rate, &d_->periodMs, mode, sizeof mode);
    d_->mode = mode;
    return true;
}

bool ProcessLoopbackCapture::run(const WasapiCapture::SinkFn& sink, std::atomic<bool>& stop, std::string& err) {
    struct Ctx { const WasapiCapture::SinkFn* sink; std::atomic<bool>* stop; } ctx{ &sink, &stop };
    char errBuf[256] = {};
    const int rc = s3d_loopback_run(
        d_->handle,
        [](void* p, const float* data, uint32_t frames, uint8_t silent, uint8_t discontinuity) {
            auto* c = static_cast<Ctx*>(p);
            (*c->sink)(data, frames, silent != 0, discontinuity != 0);
        },
        [](void* p) -> uint8_t { return static_cast<Ctx*>(p)->stop->load() ? 1 : 0; },
        &ctx, errBuf, sizeof errBuf);
    if (rc != 0) { err = errBuf; return false; }
    return true;
}

void restoreHushedSessions(const std::wstring& journal) {
    s3d_hush_restore(reinterpret_cast<const uint16_t*>(journal.c_str()));
}

struct SessionHush::Impl {
    void* handle = s3d_hush_new();
};

SessionHush::SessionHush() : d_(new Impl) {}
SessionHush::~SessionHush() {
    if (d_->handle) s3d_hush_free(d_->handle);
    delete d_;
}
float SessionHush::captureGain() const { return d_->handle ? s3d_hush_gain(d_->handle) : 1.f; }

bool SessionHush::start(const std::wstring& journal, std::string& err) {
    if (!d_->handle) { err = "COM indisponible pour baisser le son direct"; return false; }
    const std::wstring path = journal.empty() ? appDataDir() + L"\\sessions-sans-cable.txt" : journal;
    char errBuf[256] = {};
    if (s3d_hush_start(d_->handle, reinterpret_cast<const uint16_t*>(path.c_str()), errBuf, sizeof errBuf) != 0) {
        err = errBuf;
        return false;
    }
    return true;
}

void SessionHush::stop() {
    if (d_->handle) s3d_hush_stop(d_->handle);
}

} // namespace s3d
