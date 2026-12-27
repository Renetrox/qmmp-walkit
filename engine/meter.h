#pragma once
#include <qmmp/visual.h>
#include <qmmp/soundcore.h>
#include <QElapsedTimer>
#include <array>
#include <algorithm>
#include <cmath>

// One snapshot per Qt tick, shared by every window and MAKI query. Visual
// selects the blocks by output timestamp (including the device latency).
class Meter final : public Visual {
    using Pcm = std::array<float, QMMP_VISUAL_NODE_SIZE>;
    using Fft = std::array<float, QMMP_VISUAL_FFT_SIZE>;
    QElapsedTimer last;
    unsigned pcmCalls=0,fftCalls=0;
    bool ready = false;
    bool sampled=false, transformed=false, fftReady=false;
    QElapsedTimer lastFft;
    static float unit(float v) {
        return std::isfinite(v) ? std::clamp(v,-1.f,1.f) : 0.f;
    }
public:
    std::array<float,75> spectrum{};
    std::array<float,576> wave{};
    int vu[2]{};

    Meter(): Visual(nullptr) { Visual::add(this); }
    ~Meter() override {
        if(qEnvironmentVariableIsSet("WAL_VERIFY_FRAMES"))
            qInfo("WAL PCM=%u FFT=%u",pcmCalls,fftCalls);
        Visual::remove(this);
    }
    void stop() override {
        sampled=transformed=ready=fftReady=false;
        last.invalidate(); lastFft.invalidate();
    }
    bool available() const { return ready; }

    // Invalidate once per engine tick. Several scripts/windows can request
    // the same data. A VU-only skin never invokes Qmmp's FFT.
    void beginTick() {
        sampled=transformed=false;
        if(!SoundCore::instance() || SoundCore::instance()->state()!=Qmmp::Playing) stop();
    }
    void sample() {
        if(sampled)return;
        sampled=true;
        auto core=SoundCore::instance();
        if(!core || core->state()!=Qmmp::Playing) { stop(); return; }
        Pcm left{}, right{};
        ++pcmCalls;
        if(!takeData(left.data(),right.data())) {
            // The UI may poll between two output blocks. Never retain a stale peak.
            if(!last.isValid() || last.elapsed()>75) stop();
            return;
        }
        last.start();
        float peakL=0, peakR=0;
        for(size_t i=0;i<left.size();++i) {
            float l=unit(left[i]), r=unit(right[i]);
            peakL=std::max(peakL,std::abs(l));
            peakR=std::max(peakR,std::abs(r));
            left[i]=(l+r)*0.5f;
        }
        vu[0]=qRound(255*peakL);
        vu[1]=qRound(255*peakR);
        // Interpolate endpoints, preserving sample order and the duration of the block.
        for(size_t i=0;i<wave.size();++i) {
            double pos=double(i)*(left.size()-1)/(wave.size()-1);
            size_t j=size_t(pos);
            wave[i]=left[j]+float(pos-j)*(left[std::min(j+1,left.size()-1)]-left[j]);
        }
        ready=true;
    }
    bool transform(){
        if(transformed)return fftReady;
        transformed=true;
        auto core=SoundCore::instance();
        if(!core || core->state()!=Qmmp::Playing)return fftReady=false;
        Fft lf{},rf{};
        ++fftCalls;
        if(!takeFFTData(lf.data(),rf.data())){
            if(!lastFft.isValid()||lastFft.elapsed()>75)fftReady=false;
            return fftReady;
        }
        lastFft.start();
        // Qmmp 2.3 scales PCM by 32767 before its unnormalised FFT and
        // returns bins 1..N/2. Pool both channels, including every bin.
        constexpr float scale=32767.f*(QMMP_VISUAL_NODE_SIZE/2);
        size_t begin=0;
        for(size_t band=0;band<spectrum.size();++band) {
            size_t end=(band+1)*lf.size()/spectrum.size();
            float peak=0;
            for(size_t j=begin;j<end;++j) {
                if(std::isfinite(lf[j])) peak=std::max(peak,lf[j]);
                if(std::isfinite(rf[j])) peak=std::max(peak,rf[j]);
            }
            // Map -60..0 dBFS into Walkit's 0..1 range.
            spectrum[band]=peak>0 ? std::clamp(1.f+std::log10(peak/scale)/3.f,0.f,1.f) : 0.f;
            begin=end;
        }
        return fftReady=true;
    }
};
