#include "wasapi_output.h"
#include "rust_wasapi.h"

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>

namespace s3d {

std::string toUtf8(const std::wstring& w) {
    if (w.empty()) return {};
    const int n = WideCharToMultiByte(CP_UTF8, 0, w.c_str(), (int)w.size(), nullptr, 0, nullptr, nullptr);
    std::string s(n, '\0');
    WideCharToMultiByte(CP_UTF8, 0, w.c_str(), (int)w.size(), &s[0], n, nullptr, nullptr);
    return s;
}

std::wstring fromUtf8(const std::string& s) {
    if (s.empty()) return {};
    const int n = MultiByteToWideChar(CP_UTF8, 0, s.c_str(), (int)s.size(), nullptr, 0);
    std::wstring w(n, L'\0');
    MultiByteToWideChar(CP_UTF8, 0, s.c_str(), (int)s.size(), &w[0], n);
    return w;
}

bool Endpoint::isVbCable() const {
    return name.find("VB-Audio Virtual Cable") != std::string::npos ||
           name.rfind("CABLE Input", 0) == 0 || name.rfind("CABLE Output", 0) == 0;
}

bool Endpoint::isClassicVbCable() const {
    static const std::string kSuffix = "(VB-Audio Virtual Cable)";
    return name.size() >= kSuffix.size() && name.compare(name.size() - kSuffix.size(), kSuffix.size(), kSuffix) == 0;
}

std::string Endpoint::formFactorName() const {
    switch (formFactor) {
    case 0: return "peripherique reseau"; case 1: return "haut-parleurs"; case 2: return "sortie ligne";
    case 3: return "casque"; case 4: return "micro"; case 5: return "micro-casque"; case 6: return "combine";
    case 7: return "numerique"; case 8: return "S/PDIF"; case 9: return "HDMI / ecran";
    default: return "inconnu";
    }
}

static Endpoint fromRust(const S3dEndpoint& in) {
    Endpoint e;
    e.id = std::wstring(reinterpret_cast<const wchar_t*>(in.id));
    e.name = in.name;
    e.capture = in.capture != 0;
    e.isDefault = in.is_default != 0;
    e.headphones = in.headphones != 0;
    e.mixChannels = in.mix_channels;
    e.mixRate = in.mix_rate;
    e.mixMask = in.mix_mask;
    e.physicalMask = in.physical_mask;
    e.formFactor = in.form_factor;
    return e;
}

bool listEndpoints(bool capture, std::vector<Endpoint>& out, std::string& err) {
    S3dEndpoint buf[64];
    const int n = s3d_wasapi_list(capture ? 1 : 0, buf, 64);
    if (n < 0) { err = "Enumeration audio impossible"; return false; }
    for (int i = 0; i < n; ++i) out.push_back(fromRust(buf[i]));
    return true;
}

bool getEndpoint(const std::wstring& id, bool capture, Endpoint& out, std::string& err) {
    std::vector<Endpoint> all;
    if (!listEndpoints(capture, all, err)) return false;
    for (const auto& e : all) {
        if (id.empty() ? e.isDefault : e.id == id) {
            out = e;
            if (!out.mixChannels) { err = "Format du peripherique illisible : " + out.name; return false; }
            return true;
        }
    }
    err = id.empty() ? "Aucun peripherique par defaut" : "Peripherique introuvable";
    return false;
}

bool playWasapi(const std::wstring& id, int channels, uint32_t mask, int rate, const PlayOptions& opt,
                const PullFn& pull, std::atomic<bool>& stop, std::string& err, std::string* modeInfo,
                int* bufferFrames) {
    struct PlayCtx {
        const PullFn* pull;
        std::atomic<bool>* stop;
    } ctx{ &pull, &stop };
    char errBuf[256] = {};
    char modeBuf[256] = {};
    int frames = 0;
    const int rc = s3d_wasapi_play(
        reinterpret_cast<const uint16_t*>(id.c_str()), (uint32_t)channels, mask, (uint32_t)rate,
        opt.bufferMs, opt.exclusive ? 1 : 0, opt.lowLatency ? 1 : 0,
        [](void* p, float* dst, uint32_t n) -> uint32_t {
            auto* c = static_cast<PlayCtx*>(p);
            return (uint32_t)(*c->pull)(dst, n);
        },
        [](void* p) -> uint8_t { return static_cast<PlayCtx*>(p)->stop->load() ? 1 : 0; },
        &ctx, errBuf, sizeof errBuf, modeBuf, sizeof modeBuf, &frames);
    if (modeInfo) *modeInfo = modeBuf;
    if (bufferFrames) *bufferFrames = frames;
    if (rc != 0) { err = errBuf; return false; }
    return true;
}

struct WasapiCapture::Impl {
    void* handle = nullptr;
    int ch = 0, rate = 0;
    uint32_t mask = 0;
    double periodMs = 10;
    std::string mode;
};

WasapiCapture::WasapiCapture() : d_(new Impl) {}
WasapiCapture::~WasapiCapture() {
    if (d_->handle) s3d_wasapi_capture_close(d_->handle);
    delete d_;
}
int WasapiCapture::channels() const { return d_->ch; }
int WasapiCapture::rate() const { return d_->rate; }
uint32_t WasapiCapture::mask() const { return d_->mask; }
double WasapiCapture::periodMs() const { return d_->periodMs; }
std::string WasapiCapture::modeInfo() const { return d_->mode; }

bool WasapiCapture::open(const std::wstring& id, int bufferMs, std::string& err, bool lowLatency) {
    if (d_->handle) { s3d_wasapi_capture_close(d_->handle); d_->handle = nullptr; }
    char errBuf[256] = {};
    d_->handle = s3d_wasapi_capture_open(reinterpret_cast<const uint16_t*>(id.c_str()), bufferMs, lowLatency ? 1 : 0, errBuf, sizeof errBuf);
    if (!d_->handle) { err = errBuf; return false; }
    char mode[128] = {};
    s3d_wasapi_capture_info(d_->handle, &d_->ch, &d_->rate, &d_->mask, &d_->periodMs, mode, sizeof mode);
    d_->mode = mode;
    return true;
}

bool WasapiCapture::run(const SinkFn& sink, std::atomic<bool>& stop, std::string& err) {
    struct Ctx { const SinkFn* sink; std::atomic<bool>* stop; } ctx{ &sink, &stop };
    char errBuf[256] = {};
    const int rc = s3d_wasapi_capture_run(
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

bool setDefaultEndpoint(const std::wstring& id, std::string& err) {
    char errBuf[256] = {};
    if (s3d_set_default_endpoint(reinterpret_cast<const uint16_t*>(id.c_str()), errBuf, sizeof errBuf) != 0) {
        err = errBuf;
        return false;
    }
    return true;
}

bool setEndpoint71(const std::wstring& id, bool capture, int rate, std::string& err) {
    char errBuf[256] = {};
    if (s3d_set_endpoint_71(reinterpret_cast<const uint16_t*>(id.c_str()), capture ? 1 : 0, rate, errBuf, sizeof errBuf) != 0) {
        err = errBuf;
        return false;
    }
    return true;
}

struct EndpointVolumeWatch::Impl {
    void* handle = s3d_volume_new();
};

EndpointVolumeWatch::EndpointVolumeWatch() : d_(new Impl) {}
EndpointVolumeWatch::~EndpointVolumeWatch() {
    if (d_->handle) s3d_volume_free(d_->handle);
    delete d_;
}
void EndpointVolumeWatch::setExclusive(bool on) { if (d_->handle) s3d_volume_set_exclusive(d_->handle, on ? 1 : 0); }
bool EndpointVolumeWatch::digital() const { return d_->handle && s3d_volume_digital(d_->handle); }
bool EndpointVolumeWatch::muted() const { return d_->handle && s3d_volume_muted(d_->handle); }
float EndpointVolumeWatch::levelDb() const { return d_->handle ? s3d_volume_db(d_->handle) : 0.f; }
float EndpointVolumeWatch::levelPercent() const { return d_->handle ? s3d_volume_percent(d_->handle) : 100.f; }
float EndpointVolumeWatch::gain() const { return d_->handle ? s3d_volume_gain(d_->handle) : 1.f; }

bool EndpointVolumeWatch::start(const std::wstring& cableId, const std::wstring& outputId, std::string& err) {
    if (!d_->handle) { err = "Volume Windows inaccessible"; return false; }
    char errBuf[256] = {};
    if (s3d_volume_start(d_->handle, reinterpret_cast<const uint16_t*>(cableId.c_str()),
                         reinterpret_cast<const uint16_t*>(outputId.c_str()), errBuf, sizeof errBuf) != 0) {
        err = errBuf;
        return false;
    }
    return true;
}

void EndpointVolumeWatch::stop() {
    if (d_->handle) s3d_volume_stop(d_->handle);
}

void prepareProcessForAudio() { s3d_prepare_process_for_audio(); }

} // namespace s3d
