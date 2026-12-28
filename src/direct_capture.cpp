#include "direct_capture.h"
#include "engine.h"

#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <objbase.h>
#include <propidl.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <avrt.h>
#include <mmreg.h>

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <map>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

namespace s3d {

// ---------------------------------------------------------------------------------------------
// COM local : mêmes GUID que le reste du moteur Windows, sans uuid.lib.
// ---------------------------------------------------------------------------------------------
static const GUID kIID_IUnknownHush = { 0x00000000, 0x0000, 0x0000, { 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46 } };
static const GUID kIID_IAgileObject = { 0x94EA2B94, 0xE9CC, 0x49E0, { 0xC0, 0xFF, 0xEE, 0x64, 0xCA, 0x8F, 0x5B, 0x90 } };
static const GUID kIID_ActivateHandler = { 0x41D949AB, 0x9862, 0x444A, { 0x80, 0xF6, 0xC2, 0x61, 0x33, 0x4D, 0xA5, 0xEB } };
static const GUID kIID_IAudioClient = { 0x1CB9AD4C, 0xDBFA, 0x4C32, { 0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2 } };
static const GUID kIID_IAudioCaptureClient = { 0xC8ADBD64, 0xE71E, 0x48A0, { 0xA4, 0xDE, 0x18, 0x5C, 0x39, 0x5C, 0xD3, 0x17 } };
static const GUID kCLSID_MMDeviceEnumerator = { 0xBCDE0395, 0xE52F, 0x467C, { 0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E } };
static const GUID kIID_IMMDeviceEnumerator = { 0xA95664D2, 0x9614, 0x4F35, { 0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6 } };
static const GUID kIID_IAudioSessionManager2 = { 0x77AA99A0, 0x1BD6, 0x484F, { 0x8B, 0xC7, 0x2C, 0x65, 0x4C, 0x9A, 0x9B, 0x6F } };
static const GUID kIID_IAudioSessionControl2 = { 0xBFB7FF88, 0x7239, 0x4FC9, { 0x8F, 0xA2, 0x07, 0xC9, 0x50, 0xBE, 0x9C, 0x6D } };
static const GUID kIID_ISimpleAudioVolume = { 0x87CE5498, 0x68D6, 0x44E5, { 0x92, 0x15, 0x6D, 0xA4, 0x7E, 0xF8, 0x83, 0xD8 } };
static const GUID kEventContext = { 0x6E3D1C40, 0x8A21, 0x4B77, { 0x9C, 0x14, 0x53, 0x70, 0x61, 0x74, 0x69, 0x33 } };

static constexpr float kHushScale = 1.0e-4f;   // -80 dB : le son direct devient inaudible
static constexpr DWORD kLoopbackFlags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
    | 0x80000000 /*AUTOCONVERTPCM*/ | 0x08000000 /*SRC_DEFAULT_QUALITY*/;

template <class T> struct ComPtr {
    T* p = nullptr;
    ComPtr() = default;
    ComPtr(const ComPtr&) = delete;
    ComPtr& operator=(const ComPtr&) = delete;
    ~ComPtr() { reset(); }
    void reset() { if (p) { p->Release(); p = nullptr; } }
    T** operator&() { return &p; }
    T* operator->() const { return p; }
    explicit operator bool() const { return p != nullptr; }
};

struct ComInit {
    bool ok;
    ComInit() { ok = SUCCEEDED(CoInitializeEx(nullptr, COINIT_MULTITHREADED)); }
    ~ComInit() { if (ok) CoUninitialize(); }
};

static std::string hr2s(const char* what, HRESULT hr) {
    char b[200];
    snprintf(b, sizeof b, "%s (HRESULT 0x%08lX)", what, (unsigned long)hr);
    return b;
}

// Interfaces de session déclarées localement : les en-têtes MinGW anciens ne les ont pas toujours.
struct IAudioSessionControl2Local : IUnknown {
    virtual HRESULT STDMETHODCALLTYPE GetState(int*) = 0;
    virtual HRESULT STDMETHODCALLTYPE GetDisplayName(LPWSTR*) = 0;
    virtual HRESULT STDMETHODCALLTYPE SetDisplayName(LPCWSTR, LPCGUID) = 0;
    virtual HRESULT STDMETHODCALLTYPE GetIconPath(LPWSTR*) = 0;
    virtual HRESULT STDMETHODCALLTYPE SetIconPath(LPCWSTR, LPCGUID) = 0;
    virtual HRESULT STDMETHODCALLTYPE GetGroupingParam(GUID*) = 0;
    virtual HRESULT STDMETHODCALLTYPE SetGroupingParam(LPCGUID, LPCGUID) = 0;
    virtual HRESULT STDMETHODCALLTYPE RegisterAudioSessionNotification(void*) = 0;
    virtual HRESULT STDMETHODCALLTYPE UnregisterAudioSessionNotification(void*) = 0;
    virtual HRESULT STDMETHODCALLTYPE GetSessionIdentifier(LPWSTR*) = 0;
    virtual HRESULT STDMETHODCALLTYPE GetSessionInstanceIdentifier(LPWSTR*) = 0;
    virtual HRESULT STDMETHODCALLTYPE GetProcessId(DWORD*) = 0;
    virtual HRESULT STDMETHODCALLTYPE IsSystemSoundsSession() = 0;
    virtual HRESULT STDMETHODCALLTYPE SetDuckingPreference(BOOL) = 0;
};
struct ISimpleAudioVolumeLocal : IUnknown {
    virtual HRESULT STDMETHODCALLTYPE SetMasterVolume(float, LPCGUID) = 0;
    virtual HRESULT STDMETHODCALLTYPE GetMasterVolume(float*) = 0;
    virtual HRESULT STDMETHODCALLTYPE SetMute(BOOL, LPCGUID) = 0;
    virtual HRESULT STDMETHODCALLTYPE GetMute(BOOL*) = 0;
};
struct IAudioSessionEnumeratorLocal : IUnknown {
    virtual HRESULT STDMETHODCALLTYPE GetCount(int*) = 0;
    virtual HRESULT STDMETHODCALLTYPE GetSession(int, IAudioSessionControl2Local**) = 0;
};
struct IAudioSessionManager2Local : IUnknown {
    virtual HRESULT STDMETHODCALLTYPE GetAudioSessionControl(LPCGUID, DWORD, void**) = 0;
    virtual HRESULT STDMETHODCALLTYPE GetSimpleAudioVolume(LPCGUID, DWORD, void**) = 0;
    virtual HRESULT STDMETHODCALLTYPE GetSessionEnumerator(IAudioSessionEnumeratorLocal**) = 0;
    virtual HRESULT STDMETHODCALLTYPE RegisterSessionNotification(void*) = 0;
    virtual HRESULT STDMETHODCALLTYPE UnregisterSessionNotification(void*) = 0;
    virtual HRESULT STDMETHODCALLTYPE RegisterDuckNotification(LPCWSTR, void*) = 0;
    virtual HRESULT STDMETHODCALLTYPE UnregisterDuckNotification(void*) = 0;
};

struct IActivateAudioInterfaceAsyncOperationLocal : IUnknown {
    virtual HRESULT STDMETHODCALLTYPE GetActivateResult(HRESULT*, IUnknown**) = 0;
};
struct IActivateAudioInterfaceCompletionHandlerLocal : IUnknown {
    virtual HRESULT STDMETHODCALLTYPE ActivateCompleted(IActivateAudioInterfaceAsyncOperationLocal*) = 0;
};

struct ActivationHandler : IActivateAudioInterfaceCompletionHandlerLocal {
    HANDLE done = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    HRESULT activateHr = E_FAIL;
    IUnknown* unk = nullptr;
    LONG refs = 1;
    ~ActivationHandler() { if (unk) unk->Release(); if (done) CloseHandle(done); }
    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid, void** out) override {
        if (!out) return E_POINTER;
        if (riid == kIID_IUnknownHush || riid == kIID_ActivateHandler || riid == kIID_IAgileObject) {
            *out = static_cast<IActivateAudioInterfaceCompletionHandlerLocal*>(this);
            AddRef();
            return S_OK;
        }
        *out = nullptr;
        return E_NOINTERFACE;
    }
    ULONG STDMETHODCALLTYPE AddRef() override { return (ULONG)InterlockedIncrement(&refs); }
    ULONG STDMETHODCALLTYPE Release() override {
        const LONG n = InterlockedDecrement(&refs);
        if (n == 0) delete this;
        return (ULONG)n;
    }
    HRESULT STDMETHODCALLTYPE ActivateCompleted(IActivateAudioInterfaceAsyncOperationLocal* op) override {
        HRESULT hrAct = E_FAIL;
        IUnknown* u = nullptr;
        if (op) op->GetActivateResult(&hrAct, &u);
        activateHr = hrAct;
        unk = u;
        SetEvent(done);
        return S_OK;
    }
};

using ActivateAudioInterfaceAsyncFn = HRESULT(WINAPI*)(LPCWSTR, REFIID, PROPVARIANT*,
    IActivateAudioInterfaceCompletionHandlerLocal*, IActivateAudioInterfaceAsyncOperationLocal**);

static ActivateAudioInterfaceAsyncFn activateFn() {
    static ActivateAudioInterfaceAsyncFn fn = nullptr;
    static bool looked = false;
    if (!looked) {
        looked = true;
        HMODULE m = LoadLibraryW(L"Mmdevapi.dll");
        if (m) fn = (ActivateAudioInterfaceAsyncFn)GetProcAddress(m, "ActivateAudioInterfaceAsync");
    }
    return fn;
}

bool processLoopbackAvailable() {
    using RtlGetVersionFn = LONG(WINAPI*)(OSVERSIONINFOW*);
    HMODULE ntdll = GetModuleHandleW(L"ntdll.dll");
    auto rtl = ntdll ? (RtlGetVersionFn)GetProcAddress(ntdll, "RtlGetVersion") : nullptr;
    OSVERSIONINFOW vi{};
    vi.dwOSVersionInfoSize = sizeof vi;
    if (!rtl || rtl(&vi) != 0) return false;
    if (vi.dwMajorVersion > 10) return true;
    return vi.dwMajorVersion == 10 && vi.dwBuildNumber >= 19041 && activateFn() != nullptr;
}

// ---------------------------------------------------------------------------------------------
// Capture
// ---------------------------------------------------------------------------------------------
struct ProcessLoopbackCapture::Impl {
    ComInit com;
    ComPtr<IAudioClient> ac;
    ComPtr<IAudioCaptureClient> cc;
    HANDLE ev = nullptr;
    int ch = 2, rate = 48000;
    double periodMs = 10;
    std::string mode;
    std::vector<float> conv;
    ~Impl() { if (ev) CloseHandle(ev); }
};

ProcessLoopbackCapture::ProcessLoopbackCapture() : d_(new Impl) {}
ProcessLoopbackCapture::~ProcessLoopbackCapture() { delete d_; }
double ProcessLoopbackCapture::periodMs() const { return d_->periodMs; }
std::string ProcessLoopbackCapture::modeInfo() const { return d_->mode; }
int ProcessLoopbackCapture::channels() const { return d_->ch; }
int ProcessLoopbackCapture::rate() const { return d_->rate; }
uint32_t ProcessLoopbackCapture::mask() const { return 0x3; }

bool ProcessLoopbackCapture::open(int rate, std::string& err) {
    auto& d = *d_;
    if (!processLoopbackAvailable()) {
        err = "La capture sans VB-Cable demande Windows 10 version 2004 ou plus recent.";
        return false;
    }
    auto activate = activateFn();
    if (!activate) { err = "ActivateAudioInterfaceAsync introuvable"; return false; }

    // AUDIOCLIENT_ACTIVATION_PARAMS : type 1 = boucle par processus, mode 1 = tout sauf notre arbre.
    struct LoopbackParams { DWORD pid; int mode; };
    struct ActivationParams { int type; LoopbackParams loop; };
    ActivationParams params{};
    params.type = 1;
    params.loop.pid = GetCurrentProcessId();
    params.loop.mode = 1;

    PROPVARIANT pv{};
    pv.vt = VT_BLOB;
    pv.blob.cbSize = sizeof params;
    pv.blob.pBlobData = reinterpret_cast<BYTE*>(&params);

    auto* handler = new ActivationHandler();
    IActivateAudioInterfaceAsyncOperationLocal* op = nullptr;
    HRESULT hr = activate(L"VAD\\Process_Loopback", kIID_IAudioClient, &pv, handler, &op);
    if (FAILED(hr)) {
        handler->Release();
        err = hr2s("Capture sans VB-Cable refusee", hr);
        return false;
    }
    WaitForSingleObject(handler->done, 5000);
    if (op) op->Release();
    hr = handler->activateHr;
    IUnknown* unk = handler->unk;
    handler->unk = nullptr;
    handler->Release();
    if (FAILED(hr) || !unk) {
        if (unk) unk->Release();
        err = hr2s("Capture sans VB-Cable refusee", FAILED(hr) ? hr : E_FAIL);
        return false;
    }
    hr = unk->QueryInterface(kIID_IAudioClient, (void**)&d.ac);
    unk->Release();
    if (FAILED(hr) || !d.ac) { err = hr2s("Client de capture indisponible", hr); return false; }

    d.rate = rate > 0 ? rate : 48000;
    d.ch = 2;
    WAVEFORMATEX fmt{};
    fmt.wFormatTag = WAVE_FORMAT_IEEE_FLOAT;
    fmt.nChannels = 2;
    fmt.nSamplesPerSec = (DWORD)d.rate;
    fmt.wBitsPerSample = 32;
    fmt.nBlockAlign = 8;
    fmt.nAvgBytesPerSec = fmt.nSamplesPerSec * fmt.nBlockAlign;
    hr = d.ac->Initialize(AUDCLNT_SHAREMODE_SHARED, kLoopbackFlags, 0, 0, &fmt, nullptr);
    if (FAILED(hr)) { err = hr2s("Initialisation de la capture stereo refusee", hr); return false; }
    d.ev = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    if (!d.ev || FAILED(d.ac->SetEventHandle(d.ev))) { err = "Evenement de capture indisponible"; return false; }
    hr = d.ac->GetService(kIID_IAudioCaptureClient, (void**)&d.cc);
    if (FAILED(hr)) { err = hr2s("Service de capture indisponible", hr); return false; }
    d.periodMs = 10;
    d.mode = "stereo sans VB-Cable";
    return true;
}

bool ProcessLoopbackCapture::run(const WasapiCapture::SinkFn& sink, std::atomic<bool>& stop, std::string& err) {
    ComInit com;
    DWORD idx = 0;
    HANDLE mmcss = AvSetMmThreadCharacteristicsW(L"Pro Audio", &idx);
    auto& d = *d_;
    if (FAILED(d.ac->Start())) { err = "Demarrage de la capture impossible"; if (mmcss) AvRevertMmThreadCharacteristics(mmcss); return false; }
    while (!stop.load()) {
        WaitForSingleObject(d.ev, 50);
        UINT32 packet = 0;
        if (FAILED(d.cc->GetNextPacketSize(&packet))) { err = "Capture interrompue"; break; }
        while (packet > 0) {
            BYTE* data = nullptr;
            UINT32 frames = 0;
            DWORD flags = 0;
            if (FAILED(d.cc->GetBuffer(&data, &frames, &flags, nullptr, nullptr))) break;
            const bool silent = (flags & AUDCLNT_BUFFERFLAGS_SILENT) != 0;
            d.conv.resize((size_t)frames * (size_t)d.ch);
            if (silent || !data) std::fill(d.conv.begin(), d.conv.end(), 0.f);
            else std::memcpy(d.conv.data(), data, d.conv.size() * sizeof(float));
            sink(d.conv.data(), frames, silent, (flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY) != 0);
            d.cc->ReleaseBuffer(frames);
            if (FAILED(d.cc->GetNextPacketSize(&packet))) break;
        }
    }
    d.ac->Stop();
    if (mmcss) AvRevertMmThreadCharacteristics(mmcss);
    return err.empty();
}

// ---------------------------------------------------------------------------------------------
// Sessions
// ---------------------------------------------------------------------------------------------
struct SavedSession {
    std::wstring instance;
    DWORD pid = 0;
    float volume = 1.f;
    bool mute = false;
};

static std::wstring journalPath() { return appDataDir() + L"\\sessions-sans-cable.txt"; }

static void writeJournal(const std::wstring& path, const std::vector<SavedSession>& rows) {
    FILE* f = _wfopen(path.c_str(), L"wb");
    if (!f) return;
    for (const auto& r : rows) {
        // instance peut contenir des espaces : le reste de la ligne après le second séparateur.
        std::string id = toUtf8(r.instance);
        fprintf(f, "%lu %.8f %d %s\n", (unsigned long)r.pid, r.volume, r.mute ? 1 : 0, id.c_str());
    }
    fclose(f);
}

static std::vector<SavedSession> readJournal(const std::wstring& path) {
    std::vector<SavedSession> rows;
    FILE* f = _wfopen(path.c_str(), L"rb");
    if (!f) return rows;
    char line[1024];
    while (fgets(line, sizeof line, f)) {
        unsigned long pid = 0;
        float vol = 1.f;
        int mute = 0;
        int n = 0;
        if (sscanf(line, "%lu %f %d %n", &pid, &vol, &mute, &n) < 3) continue;
        SavedSession s;
        s.pid = (DWORD)pid;
        s.volume = vol;
        s.mute = mute != 0;
        std::string id = line + n;
        while (!id.empty() && (id.back() == '\n' || id.back() == '\r')) id.pop_back();
        s.instance = fromUtf8(id);
        rows.push_back(std::move(s));
    }
    fclose(f);
    return rows;
}

template <class Fn>
static void forEachRenderSession(Fn&& fn) {
    ComPtr<IMMDeviceEnumerator> en;
    if (FAILED(CoCreateInstance(kCLSID_MMDeviceEnumerator, nullptr, CLSCTX_ALL, kIID_IMMDeviceEnumerator, (void**)&en))) return;
    ComPtr<IMMDeviceCollection> col;
    if (FAILED(en->EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE, &col)) || !col) return;
    UINT n = 0;
    col->GetCount(&n);
    for (UINT i = 0; i < n; ++i) {
        ComPtr<IMMDevice> dev;
        if (FAILED(col->Item(i, &dev)) || !dev) continue;
        ComPtr<IAudioSessionManager2Local> mgr;
        if (FAILED(dev->Activate(kIID_IAudioSessionManager2, CLSCTX_ALL, nullptr, (void**)&mgr)) || !mgr) continue;
        ComPtr<IAudioSessionEnumeratorLocal> sessions;
        if (FAILED(mgr->GetSessionEnumerator(&sessions)) || !sessions) continue;
        int count = 0;
        sessions->GetCount(&count);
        for (int k = 0; k < count; ++k) {
            // GetSession rend IAudioSessionControl : il faut demander IAudioSessionControl2.
            IUnknown* raw = nullptr;
            if (FAILED(sessions->GetSession(k, reinterpret_cast<IAudioSessionControl2Local**>(&raw))) || !raw) continue;
            ComPtr<IAudioSessionControl2Local> ctl;
            const HRESULT qi = raw->QueryInterface(kIID_IAudioSessionControl2, (void**)&ctl);
            raw->Release();
            if (FAILED(qi) || !ctl) continue;
            fn(ctl.p);
        }
    }
}

static bool sessionIdentity(IAudioSessionControl2Local* ctl, std::wstring& instance, DWORD& pid) {
    pid = 0;
    ctl->GetProcessId(&pid);
    LPWSTR id = nullptr;
    if (FAILED(ctl->GetSessionInstanceIdentifier(&id)) || !id) return false;
    instance = id;
    CoTaskMemFree(id);
    return true;
}

void restoreHushedSessions(const std::wstring& journal) {
    const auto rows = readJournal(journal);
    if (rows.empty()) { DeleteFileW(journal.c_str()); return; }
    ComInit com;
    forEachRenderSession([&](IAudioSessionControl2Local* ctl) {
        std::wstring instance;
        DWORD pid = 0;
        if (!sessionIdentity(ctl, instance, pid)) return;
        const SavedSession* hit = nullptr;
        for (const auto& r : rows) if (!r.instance.empty() && r.instance == instance) { hit = &r; break; }
        if (!hit) for (const auto& r : rows) if (r.pid != 0 && r.pid == pid) { hit = &r; break; }
        if (!hit) return;
        ComPtr<ISimpleAudioVolumeLocal> vol;
        if (FAILED(ctl->QueryInterface(kIID_ISimpleAudioVolume, (void**)&vol)) || !vol) return;
        vol->SetMasterVolume(std::clamp(hit->volume, 0.f, 1.f), &kEventContext);
        vol->SetMute(hit->mute ? TRUE : FALSE, &kEventContext);
    });
    DeleteFileW(journal.c_str());
}

struct SessionHush::Impl {
    std::wstring journal;
    std::mutex mu;
    std::map<std::wstring, SavedSession> saved;
    std::atomic<float> gain{ 1.f / kHushScale };
    std::atomic<bool> stop{ false };
    std::thread watcher;
};

SessionHush::SessionHush() : d_(new Impl) {}
SessionHush::~SessionHush() { stop(); delete d_; }
float SessionHush::captureGain() const { return d_->gain.load(); }

static void hushOnce(SessionHush& self) {
    SessionHush::Impl& d = *self.d_;
    const DWORD self = GetCurrentProcessId();
    std::vector<SavedSession> snapshot;
    forEachRenderSession([&](IAudioSessionControl2Local* ctl) {
        std::wstring instance;
        DWORD pid = 0;
        if (!sessionIdentity(ctl, instance, pid)) return;
        if (pid == self) return;
        ComPtr<ISimpleAudioVolumeLocal> vol;
        if (FAILED(ctl->QueryInterface(kIID_ISimpleAudioVolume, (void**)&vol)) || !vol) return;
        float cur = 1.f;
        BOOL mute = FALSE;
        vol->GetMasterVolume(&cur);
        vol->GetMute(&mute);
        std::lock_guard<std::mutex> lk(d.mu);
        auto it = d.saved.find(instance);
        if (it == d.saved.end()) {
            SavedSession s;
            s.instance = instance;
            s.pid = pid;
            s.volume = cur;
            s.mute = mute != FALSE;
            it = d.saved.emplace(instance, s).first;
        } else if (!mute && std::fabs(cur - it->second.volume * kHushScale) > 1e-6f && cur > kHushScale * 0.5f) {
            // L'utilisateur a bougé le volume de cette application : on mémorise le nouveau niveau.
            it->second.volume = std::clamp(cur, 0.f, 1.f);
            it->second.mute = false;
        }
        if (mute && it->second.mute) return;          // déjà en sourdine avant nous, ou par l'utilisateur
        if (mute && !it->second.mute) {
            it->second.mute = true;                   // sourdine demandée pendant la lecture
            return;
        }
        it->second.mute = false;
        const float target = std::clamp(it->second.volume * kHushScale, 0.f, 1.f);
        if (std::fabs(cur - target) > 1e-7f) vol->SetMasterVolume(target, &kEventContext);
        if (mute) vol->SetMute(FALSE, &kEventContext);
    });
    {
        std::lock_guard<std::mutex> lk(d.mu);
        snapshot.reserve(d.saved.size());
        for (const auto& kv : d.saved) snapshot.push_back(kv.second);
    }
    writeJournal(d.journal, snapshot);
    d.gain = 1.f / kHushScale;
}

bool SessionHush::start(const std::wstring& journal, std::string& err) {
    stop();
    d_->journal = journal.empty() ? journalPath() : journal;
    d_->stop = false;
    d_->saved.clear();
    ComInit com;
    if (!com.ok) { err = "COM indisponible pour baisser le son direct"; return false; }
    hushOnce(*this);
    d_->watcher = std::thread([this] {
        ComInit com;
        while (!d_->stop.load()) {
            hushOnce(*this);
            for (int i = 0; i < 5 && !d_->stop.load(); ++i) Sleep(50);
        }
    });
    return true;
}

void SessionHush::stop() {
    if (!d_) return;
    d_->stop = true;
    if (d_->watcher.joinable()) d_->watcher.join();
    if (!d_->journal.empty()) restoreHushedSessions(d_->journal);
    d_->saved.clear();
    d_->gain = 1.f;
}

} // namespace s3d
