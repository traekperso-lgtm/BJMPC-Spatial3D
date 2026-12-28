// Spatial3D — capture du son des autres applications, sans VB-Cable (Windows 10 2004+).
// La capture par processus est stéréo : Windows a déjà mélangé chaque application.
// Les sessions des autres applications sont baissées d'un facteur fixe, puis ce facteur
// est compensé à la capture, pour que seul le son spatialisé sorte des haut-parleurs.
#pragma once
#include "wasapi_output.h"
#include <atomic>
#include <string>

namespace s3d {

// Windows 10 version 2004 (build 19041) ou plus récent.
bool processLoopbackAvailable();

class ProcessLoopbackCapture {
public:
    ProcessLoopbackCapture();
    ~ProcessLoopbackCapture();
    ProcessLoopbackCapture(const ProcessLoopbackCapture&) = delete;
    ProcessLoopbackCapture& operator=(const ProcessLoopbackCapture&) = delete;
    // rate : fréquence de la vraie sortie, pour éviter un rééchantillonnage de plus.
    bool open(int rate, std::string& err);
    double periodMs() const;
    std::string modeInfo() const;
    int channels() const;
    int rate() const;
    uint32_t mask() const;
    bool run(const WasapiCapture::SinkFn& sink, std::atomic<bool>& stop, std::string& err);
private:
    struct Impl;
    Impl* d_;
};

// Baisse le volume de session des autres applications et le rétablit à l'arrêt.
// Le journal permet de rétablir le son si Spatial3D s'est arrêté sans passer par stop().
class SessionHush {
public:
    SessionHush();
    ~SessionHush();
    SessionHush(const SessionHush&) = delete;
    SessionHush& operator=(const SessionHush&) = delete;
    bool start(const std::wstring& journal, std::string& err);
    void stop();
    float captureGain() const;
private:
    struct Impl;
    Impl* d_;
    void hushOnce();
};

// Rétablit les volumes notés dans le journal, puis l'efface. Sans journal, ne fait rien.
void restoreHushedSessions(const std::wstring& journal);

} // namespace s3d
