#include "engine.h"
#include "direct_capture.h"
#include "rust_host.h"
#include "dsp.h"
#include <cstring>
#include "live_core.h"
#include "renderer.h"

#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#include <algorithm>
#include <cctype>
#include <chrono>
#include <cstdio>
#include <future>
#include <map>
#include <sstream>

namespace s3d {

// =============================================================================================
//  Fichiers de configuration
// =============================================================================================
std::wstring appDataDir() {
    wchar_t buf[MAX_PATH] = {};
    DWORD n = GetEnvironmentVariableW(L"LOCALAPPDATA", buf, MAX_PATH);
    std::wstring dir = n ? std::wstring(buf) + L"\\Spatial3D" : L".";
    CreateDirectoryW(dir.c_str(), nullptr);
    return dir;
}

static std::string readFile(const std::wstring& path) {
    FILE* f = _wfopen(path.c_str(), L"rb");
    if (!f) return {};
    std::string s; char buf[4096]; size_t n;
    while ((n = fread(buf, 1, sizeof buf, f)) > 0) s.append(buf, n);
    fclose(f);
    return s;
}
static void writeFile(const std::wstring& path, const std::string& s) {
    FILE* f = _wfopen(path.c_str(), L"wb");
    if (!f) return;
    fwrite(s.data(), 1, s.size(), f);
    fclose(f);
}

std::wstring loadSavedOutput() {
    std::string s = readFile(appDataDir() + L"\\sortie.txt");
    while (!s.empty() && (s.back() == '\n' || s.back() == '\r')) s.pop_back();
    return fromUtf8(s);
}
void saveOutput(const std::wstring& id) { writeFile(appDataDir() + L"\\sortie.txt", toUtf8(id)); }

Settings loadSettings() {
    Settings s;
    std::istringstream in(readFile(appDataDir() + L"\\config.ini"));
    std::map<std::string, std::string> kv;
    for (std::string line; std::getline(in, line);) {
        if (!line.empty() && line.back() == '\r') line.pop_back();
        const size_t eq = line.find('=');
        if (eq != std::string::npos) kv[line.substr(0, eq)] = line.substr(eq + 1);
    }
    auto num = [&](const char* k, double def) { auto it = kv.find(k); return it == kv.end() ? def : atof(it->second.c_str()); };
    auto flag = [&](const char* k, bool def) { auto it = kv.find(k); return it == kv.end() ? def : it->second == "1"; };
    if (kv.count("sortie")) s.outputId = fromUtf8(kv["sortie"]);
    else s.outputId = loadSavedOutput();
    if (kv.count("disposition")) s.layout = kv["disposition"];
    if (kv.count("sofa")) s.sofaPath = kv["sofa"];
    s.spreadDeg = num("etalement", 0);
    s.room = num("piece", -1);
    s.gainDb = num("volume", 0);
    s.marginMs = std::max(12, (int)num("marge", 12));   // anciennes versions : 6 ms, trop juste
    s.keepDefault = true;   // la sortie Windows n'est plus basculée
    s.exclusive = flag("exclusif", false);
    s.lowLatency = flag("faible_latence", true);
    s.followCableVolume = flag("suivre_volume_windows", true);
    s.rotation8d = flag("effet_8d", false);
    if (kv.count("positions")) s.speakerPos = kv["positions"];
    s.liveOnLaunch = flag("temps_reel_au_lancement", false);
    s.closeToTray = flag("fermer_dans_zone_notif", true);
    s.startWithWindows = flag("demarrer_avec_windows", false);
    return s;
}

void saveSettings(const Settings& s) {
    std::ostringstream o;
    o << "sortie=" << toUtf8(s.outputId) << "\n"
      << "disposition=" << s.layout << "\n"
      << "sofa=" << s.sofaPath << "\n"
      << "etalement=" << s.spreadDeg << "\n"
      << "piece=" << s.room << "\n"
      << "volume=" << s.gainDb << "\n"
      << "marge=" << s.marginMs << "\n"
      << "garder_sortie=1\n"
      << "exclusif=" << (s.exclusive ? 1 : 0) << "\n"
      << "faible_latence=" << (s.lowLatency ? 1 : 0) << "\n"
      << "suivre_volume_windows=" << (s.followCableVolume ? 1 : 0) << "\n"
      << "effet_8d=" << (s.rotation8d ? 1 : 0) << "\n"
      << "positions=" << s.speakerPos << "\n"
      << "temps_reel_au_lancement=" << (s.liveOnLaunch ? 1 : 0) << "\n"
      << "fermer_dans_zone_notif=" << (s.closeToTray ? 1 : 0) << "\n"
      << "demarrer_avec_windows=" << (s.startWithWindows ? 1 : 0) << "\n";
    writeFile(appDataDir() + L"\\config.ini", o.str());
    if (!s.outputId.empty()) saveOutput(s.outputId);
}

void setStartWithWindows(bool on, const std::wstring& args) {
    HKEY k;
    if (RegOpenKeyExW(HKEY_CURRENT_USER, L"Software\\Microsoft\\Windows\\CurrentVersion\\Run", 0, KEY_SET_VALUE, &k) != ERROR_SUCCESS) return;
    if (on) {
        wchar_t exe[MAX_PATH] = {};
        GetModuleFileNameW(nullptr, exe, MAX_PATH);
        const std::wstring cmd = L"\"" + std::wstring(exe) + L"\" " + args;
        RegSetValueExW(k, L"Spatial3D", 0, REG_SZ, (const BYTE*)cmd.c_str(), (DWORD)((cmd.size() + 1) * sizeof(wchar_t)));
    } else {
        RegDeleteValueW(k, L"Spatial3D");
    }
    RegCloseKey(k);
}

// =============================================================================================
//  Utilitaires
// =============================================================================================
void Meters::feed(std::atomic<float>* m, const float* x, size_t frames, int ch) {
    const int n = std::min(ch, kMaxMeters);
    float pk[kMaxMeters] = {};
    for (size_t f = 0; f < frames; ++f)
        for (int c = 0; c < n; ++c) pk[c] = std::max(pk[c], std::fabs(x[f * ch + c]));
    for (int c = 0; c < n; ++c) {
        float cur = m[c].load();
        while (pk[c] > cur && !m[c].compare_exchange_weak(cur, pk[c])) {}
    }
}

Layout layoutForEndpoint(const Endpoint& e) {
    Layout out;
    if (e.headphones) { layoutFromName("casque", out); return out; }
    uint32_t m = e.mixMask;
    if (e.physicalMask && (e.physicalMask & ~e.mixMask) == 0) m = e.physicalMask;
    return layoutFromMask(m);
}

Layout layoutFor(const Settings& s, const Endpoint& e) {
    Layout l;
    if (s.layout == "auto" || !layoutFromName(s.layout, l)) l = layoutForEndpoint(e);
    applySpeakerOverrides(l, s.speakerPos);
    return l;
}

bool resolveOutput(const Settings& s, Endpoint& out, std::string& err) {
    std::vector<Endpoint> v;
    if (!listEndpoints(false, v, err)) return false;
    auto pick = [&](const std::wstring& id) {
        for (auto& e : v) if (!id.empty() && e.id == id && !e.isVbCable()) { out = e; return true; }
        return false;
    };
    if (pick(s.outputId) || pick(loadSavedOutput())) return true;
    for (auto& e : v) if (e.isDefault && !e.isVbCable()) { out = e; return true; }
    for (auto& e : v) if (!e.isVbCable()) { out = e; return true; }
    err = "Aucune sortie audio reelle trouvee";
    return false;
}

// Si une ancienne version a laissé un câble virtuel comme sortie par défaut, on remet la vraie carte.
// Spatial3D ne change plus la sortie Windows pour le temps réel.
static void releaseLeftoverVirtualDefault(const Endpoint& realOut) {
    Endpoint cur;
    std::string ignore;
    if (!getEndpoint(L"", false, cur, ignore) || !cur.isVbCable()) return;
    if (!realOut.id.empty()) setDefaultEndpoint(realOut.id, ignore);
}

static Scene makeScene(const std::vector<VirtualSource>& src, int inCh, const Layout& out, const RenderOptions& opt) {
    Scene sc;
    sc.out = out; sc.sources = src; sc.inChannels = inCh; sc.outChannels = out.headphones ? 2 : (int)out.speakers.size();
    if (!out.headphones) sc.matrix = buildSpeakerMatrix(src, inCh, out, opt);
    return sc;
}

static RenderOptions optionsFor(const Settings& s, const Layout& out) {
    RenderOptions o;
    // Réglages figés pour la fidélité : image nette (pas d'étalement), pièce virtuelle seulement au casque
    o.spreadDeg = 0;
    o.room = out.headphones ? 0.15 : 0.0;
    o.sofaPath = s.sofaPath;
    o.rotatePeriodSec = out.headphones && s.rotation8d ? kRotation8dPeriodSec : 0;   // effet, sur demande
    return o;
}


// =============================================================================================
//  Temps réel — le traitement est dans spatial3d-engine
// =============================================================================================
struct LiveEngine::Impl {
    void* live = s3d_live_create();
    Scene scene;
    std::vector<VirtualSource> sources;
    std::vector<int> ids;
    RenderOptions opt;
    int inCh = 2;
    ~Impl() { if (live) s3d_live_destroy(live); }
};

LiveEngine::LiveEngine() = default;
LiveEngine::~LiveEngine() { stop(); }

static void packSpeakers(const Layout& out, std::vector<S3dOutSpeaker>& speakers) {
    speakers.clear();
    for (const auto& sp : out.speakers) {
        S3dOutSpeaker s{};
        s.id = sp.id; s.az = (float)sp.az; s.el = (float)sp.el; s.dist = (float)sp.dist; s.lfe = sp.lfe ? 1 : 0;
        speakers.push_back(s);
    }
}
static void packSources(const std::vector<VirtualSource>& src, std::vector<S3dSource>& out, std::vector<std::vector<float>>& weights) {
    weights.clear(); out.clear();
    for (const auto& s : src) weights.push_back(s.w);
    for (size_t i = 0; i < src.size(); ++i) {
        S3dSource s{};
        s.az = (float)src[i].az; s.el = (float)src[i].el; s.dist = (float)src[i].dist; s.lfe = src[i].lfe ? 1 : 0;
        s.weight_count = (uint32_t)weights[i].size();
        s.weights = weights[i].data();
        out.push_back(s);
    }
}

bool LiveEngine::start(const Settings& s, std::string& err) {
    stop();
    d_ = std::make_unique<Impl>();
    meters.reset();
    Endpoint ep;
    if (!resolveOutput(s, ep, err)) return false;
    saveOutput(ep.id);
    restoreHushedSessions(appDataDir() + L"\\sessions-sans-cable.txt");
    releaseLeftoverVirtualDefault(ep);
    if (!processLoopbackAvailable()) {
        err = "Le son 3D en direct demande Windows 10 version 2004 ou plus recent.";
        return false;
    }
    const int rate = ep.mixRate > 0 ? ep.mixRate : 48000;
    Layout inLay; layoutFromName("2.0", inLay);
    std::vector<int> ids;
    for (auto& sp : inLay.speakers) ids.push_back(sp.id);
    auto sources = sourcesFromChannels(ids);
    const Layout outL = layoutFor(s, ep);
    if (outL.headphones) applyVirtualSpeakerOverrides(sources, ids, s.speakerPos);
    const RenderOptions opt = optionsFor(s, outL);
    d_->sources = sources; d_->ids = ids; d_->opt = opt; d_->inCh = 2;
    d_->scene = makeScene(sources, 2, outL, opt);
    d_->scene.inIds = ids;
    d_->scene.inputName = "Stereo des applications";
    d_->scene.outputName = ep.name;

    std::vector<S3dOutSpeaker> speakers;
    packSpeakers(outL, speakers);
    std::vector<S3dSource> packed;
    std::vector<std::vector<float>> weights;
    packSources(sources, packed, weights);
    const std::string outId = toUtf8(ep.id);
    const std::string journal = toUtf8(appDataDir() + L"\\sessions-sans-cable.txt");
    S3dLiveConfig cfg{};
    cfg.output_id = (const uint8_t*)outId.data();
    cfg.output_id_len = (uint32_t)outId.size();
    cfg.sample_rate = rate;
    cfg.headphones = outL.headphones ? 1 : 0;
    cfg.speakers = speakers.data();
    cfg.speaker_count = (uint32_t)speakers.size();
    cfg.sources = packed.data();
    cfg.source_count = (uint32_t)packed.size();
    cfg.in_ch = 2;
    cfg.room = (float)opt.room;
    cfg.rotate = opt.rotatePeriodSec > 0 ? 1 : 0;
    cfg.gain = gain_.load();
    cfg.margin_ms = s.marginMs;
    cfg.exclusive = s.exclusive ? 1 : 0;
    cfg.low_latency = s.lowLatency ? 1 : 0;
    cfg.follow_volume = s.followCableVolume ? 1 : 0;
    cfg.journal = (const uint8_t*)journal.data();
    cfg.journal_len = (uint32_t)journal.size();
    setGainDb(s.gainDb);
    cfg.gain = gain_.load();
    char buf[256] = {};
    if (s3d_live_start(d_->live, &cfg, buf, sizeof buf) != 0) {
        err = buf;
        return false;
    }
    s3d_live_gain(d_->live, gain_.load());
    S3dLiveStatus st{};
    s3d_live_status(d_->live, &st);
    d_->scene.plan = st.plan;
    running_ = true;
    return true;
}

void LiveEngine::setGainDb(double db) {
    gain_ = (float)std::pow(10.0, db / 20.0);
    if (d_ && d_->live) s3d_live_gain(d_->live, gain_.load());
}

void LiveEngine::stop() {
    if (d_ && d_->live) s3d_live_stop(d_->live);
    running_ = false;
    meters.reset();
}

LiveEngine::Status LiveEngine::status() const {
    Status st;
    if (!d_ || !d_->live) return st;
    float inM[32] = {}, outM[32] = {};
    s3d_live_meters(d_->live, inM, outM);
    for (int i = 0; i < kMaxMeters; ++i) {
        float cur = meters.in[i].load();
        while (inM[i] > cur && !meters.in[i].compare_exchange_weak(cur, inM[i])) {}
        cur = meters.out[i].load();
        while (outM[i] > cur && !meters.out[i].compare_exchange_weak(cur, outM[i])) {}
    }
    S3dLiveStatus rs{};
    s3d_live_status(d_->live, &rs);
    st.running = rs.running != 0;
    st.idle = rs.idle != 0;
    st.marginMs = rs.margin_ms; st.lowMs = rs.low_ms; st.driftPpm = rs.drift_ppm;
    st.underruns = rs.underruns; st.drops = rs.drops; st.captureGlitches = rs.capture_glitches;
    st.outputMode = rs.output_mode; st.captureMode = rs.capture_mode;
    st.capturePeriodMs = rs.capture_period_ms; st.processingMs = rs.processing_ms;
    st.outputBufferMs = rs.output_buffer_ms; st.totalLatencyMs = rs.total_latency_ms;
    st.error = rs.error; st.warning = rs.warning;
    st.followVolume = rs.follow_volume != 0;
    st.windowsMuted = rs.windows_muted != 0;
    st.windowsVolumeDb = rs.windows_volume_db;
    st.windowsVolumePct = rs.windows_volume_pct;
    st.volumeDigital = rs.volume_digital != 0;
    if (!st.running) running_ = false;
    return st;
}

Scene LiveEngine::scene() const {
    if (!d_) return Scene{};
    return d_->scene;
}

bool LiveEngine::moveSpeakers(const Layout& out) {
    if (!d_ || !running_) return false;
    if (out.headphones || d_->scene.out.headphones || out.speakers.size() != d_->scene.out.speakers.size()) return false;
    std::vector<S3dOutSpeaker> speakers;
    packSpeakers(out, speakers);
    std::vector<S3dSource> packed;
    std::vector<std::vector<float>> weights;
    packSources(d_->sources, packed, weights);
    if (s3d_live_replace(d_->live, 0, speakers.data(), (uint32_t)speakers.size(), packed.data(), (uint32_t)packed.size()) != 0)
        return false;
    d_->scene = makeScene(d_->sources, d_->inCh, out, d_->opt);
    d_->scene.inIds = d_->ids;
    d_->scene.inputName = "Stereo des applications";
    d_->scene.outputName = d_->scene.outputName;
    return true;
}

bool LiveEngine::moveVirtualSpeakers(const std::vector<VirtualSource>& src) {
    if (!d_ || !running_) return false;
    if (!d_->scene.out.headphones || src.size() != d_->sources.size()) return false;
    std::vector<VirtualSource> ns = d_->sources;
    for (size_t k = 0; k < ns.size(); ++k) { ns[k].az = src[k].az; ns[k].el = src[k].el; ns[k].dist = src[k].dist; }
    std::vector<S3dOutSpeaker> speakers;
    packSpeakers(d_->scene.out, speakers);
    std::vector<S3dSource> packed;
    std::vector<std::vector<float>> weights;
    packSources(ns, packed, weights);
    if (s3d_live_replace(d_->live, 1, speakers.data(), (uint32_t)speakers.size(), packed.data(), (uint32_t)packed.size()) != 0)
        return false;
    d_->sources = ns;
    d_->scene.sources = ns;
    return true;
}

} // namespace s3d
