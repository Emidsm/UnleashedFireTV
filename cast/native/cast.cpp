// Une UxPlay (protocolo AirPlay) con Android: MediaCodec para el video, AAudio para el sonido.
// Sincronia: cada paquete trae la hora del iPhone ya convertida a nuestro reloj; todo se presenta
// `delay` despues de esa hora, asi que imagen y sonido coinciden sin depender de la red.
#include <aaudio/AAudio.h>
#include <android/log.h>
#include <android/native_window_jni.h>
#include <jni.h>
#include <media/NdkMediaCodec.h>
#include <pthread.h>
#include <time.h>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <condition_variable>
#include <cstring>
#include <deque>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

#include "ALACBitUtilities.h"
#include "ALACDecoder.h"

extern "C" {
#include "dnssd.h"
#include "logger.h"
#include "raop.h"
}

#define LOG(...) __android_log_print(ANDROID_LOG_INFO, "cast", __VA_ARGS__)
#define ERR(...) __android_log_print(ANDROID_LOG_ERROR, "cast", __VA_ARGS__)

using Bytes = std::vector<uint8_t>;
static constexpr int64_t MS = 1000000;

// Los mismos numeros que Air.java
enum Event { MIRROR_START = 1, MIRROR_SIZE, MIRROR_STOP, URL_PLAY, URL_SEEK, URL_RATE, URL_STOP, VOLUME, AUDIO_START, AUDIO_STOP, META };

static JavaVM *g_vm;
static jclass g_cls;
static jmethodID g_event, g_cover;

static JNIEnv *env() {
    static pthread_key_t key;
    static std::once_flag once;
    std::call_once(once, [] { pthread_key_create(&key, [](void *) { g_vm->DetachCurrentThread(); }); });
    JNIEnv *e = nullptr;
    if (g_vm->GetEnv((void **)&e, JNI_VERSION_1_6) != JNI_OK) {
        g_vm->AttachCurrentThread(&e, nullptr);
        pthread_setspecific(key, e);
    }
    return e;
}

static void emit(Event what, double a = 0, double b = 0, const std::string &s = "") {
    JNIEnv *e = env();
    // Los textos vienen de la red: se pasan como bytes y Java los decodifica sin fallar.
    jbyteArray t = e->NewByteArray((jsize)s.size());
    if (!t) return;
    e->SetByteArrayRegion(t, 0, (jsize)s.size(), (const jbyte *)s.data());
    e->CallStaticVoidMethod(g_cls, g_event, (jint)what, (jdouble)a, (jdouble)b, t);
    if (e->ExceptionCheck()) e->ExceptionClear();
    e->DeleteLocalRef(t);
}

static int64_t mono() {
    timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000000000LL + t.tv_nsec;
}

// ---------------------------------------------------------------- reloj de presentacion
// Minimo: la salida HDMI del stick ya tarda mas de 100 ms y hace falta algo de colchon.
static constexpr int64_t DELAY_MIN = 200 * MS, DELAY_MAX = 600 * MS;
static std::atomic<int64_t> g_delay{DELAY_MIN};
static struct {
    std::mutex m;
    std::vector<int64_t> ages;
    int64_t since;
    int up, down;
} g_win;

static void sync_reset() {
    std::lock_guard<std::mutex> l(g_win.m);
    g_delay = DELAY_MIN;
    g_win.ages.clear();
    g_win.since = 0;
    g_win.up = g_win.down = 0;
}

/// Ajusta el retardo a lo que tarda la red, por ventanas de 2 s: sube si va justo de forma sostenida
/// (un tiron aislado no cuenta) y vuelve a bajar cuando mejora, para no arrastrar lag.
static void sync_learn(int64_t age, int64_t now) {
    std::lock_guard<std::mutex> l(g_win.m);
    auto &w = g_win;
    if (!w.since) w.since = now;
    w.ages.push_back(age);
    if (now - w.since < 2000 * MS || w.ages.size() < 40) return;
    auto p90 = w.ages.begin() + (long)(w.ages.size() * 9 / 10);
    std::nth_element(w.ages.begin(), p90, w.ages.end());
    int64_t want = std::clamp(*p90 + 60 * MS, DELAY_MIN, DELAY_MAX), cur = g_delay;
    w.ages.clear();
    w.since = now;
    w.up = want > cur + 15 * MS ? w.up + 1 : 0;
    w.down = want < cur - 40 * MS ? w.down + 1 : 0;
    if (w.up < 2 && w.down < 4) return;
    w.up = w.down = 0;
    g_delay = want;
    LOG("retardo %lld ms", (long long)(want / MS));
}

/// Hora (reloj monotono) a la que toca presentar un paquete.
static int64_t due(uint64_t ntp_local) {
    int64_t now = mono();
    if (!ntp_local) return now + g_delay;
    int64_t age = (int64_t)(get_local_time() - ntp_local);
    if (age > 4000 * MS || age < -4000 * MS) return now + g_delay;  // marca de tiempo sin sentido
    sync_learn(age, now);
    return now - age + g_delay;
}

// ---------------------------------------------------------------- tamano segun el SPS
/// Lector de bits con codigos Exp-Golomb, saltando los bytes de emulacion (00 00 03).
struct Bits {
    std::vector<uint8_t> d;
    size_t i = 0;
    Bits(const uint8_t *p, size_t n) {
        for (size_t k = 0; k < n; k++)
            if (!(k >= 2 && p[k] == 3 && !p[k - 1] && !p[k - 2])) d.push_back(p[k]);
    }
    uint32_t u(int n) {
        uint32_t v = 0;
        for (; n > 0; n--, i++) v = v << 1 | (i / 8 < d.size() ? d[i / 8] >> (7 - i % 8) & 1 : 0);
        return v;
    }
    uint32_t ue() {
        int z = 0;
        while (z < 32 && i / 8 < d.size() && !u(1)) z++;
        return z ? (1u << (z & 31)) - 1 + u(z) : 0;
    }
    int32_t se() {
        uint32_t v = ue();
        return v & 1 ? (int32_t)(v / 2 + 1) : -(int32_t)(v / 2);
    }
};

/// Tamano visible de un SPS H.264 (sin codigo de inicio). El decodificador informa del relleno, no de esto.
static bool sps_size(const uint8_t *p, size_t n, int &w, int &h) {
    if (n < 5) return false;
    Bits b(p + 1, n - 1);
    uint32_t profile = b.u(8);
    b.u(16);
    b.ue();
    uint32_t chroma = 1;
    if (profile == 100 || profile == 110 || profile == 122 || profile == 244 || profile == 44 || profile == 83 || profile == 86) {
        chroma = b.ue();
        if (chroma == 3) b.u(1);
        b.ue(), b.ue(), b.u(1);
        if (b.u(1))
            for (int k = 0; k < (chroma == 3 ? 12 : 8); k++)
                if (b.u(1))
                    for (int j = 0, last = 8, next = 8; j < (k < 6 ? 16 : 64); j++) {
                        if (next) next = (last + b.se() + 256) % 256;
                        last = next ? next : last;
                    }
    }
    b.ue();
    uint32_t poc = b.ue();
    if (poc == 0) b.ue();
    if (poc == 1) {
        b.u(1), b.se(), b.se();
        for (uint32_t k = std::min(b.ue(), 255u); k; k--) b.se();
    }
    b.ue(), b.u(1);
    int mw = (int)b.ue() + 1, mh = (int)b.ue() + 1, frame = (int)b.u(1);
    if (!frame) b.u(1);
    b.u(1);
    w = mw * 16;
    h = mh * 16 * (2 - frame);
    if (b.u(1)) {
        int cx = chroma == 1 || chroma == 2 ? 2 : 1, cy = (chroma == 1 ? 2 : 1) * (2 - frame);
        int l = (int)b.ue(), r = (int)b.ue(), t = (int)b.ue(), o = (int)b.ue();
        w -= (l + r) * cx;
        h -= (t + o) * cy;
    }
    return w > 0 && h > 0 && w <= 8192 && h <= 8192;
}

// ---------------------------------------------------------------- video
struct Frame {
    Bytes data;
    int64_t due;
    bool hevc;
};

class Video {
  public:
    void push(const video_decode_struct *v) {
        if (v->data_len < 5 || v->data[0] != 0) return;  // UxPlay marca asi los datos corruptos
        std::lock_guard<std::mutex> l(m);
        // Solo crece mientras se abre la pantalla. Si nadie lo consume, se descarta todo y se espera otro IDR.
        if (q.size() > 400) q.clear();
        q.push_back({Bytes(v->data, v->data + v->data_len), due(v->ntp_time_local), v->is_h265});
        if (!th.joinable()) th = std::thread([this] { run(); });
        cv.notify_one();
    }

    void window(ANativeWindow *w) {
        std::unique_lock<std::mutex> l(m);
        next = w;
        dirty = true;
        cv.notify_one();
        // Al soltar la ventana hay que esperar: Android la destruye en cuanto volvemos.
        if (th.joinable()) cv_done.wait_for(l, std::chrono::seconds(2), [this] { return !dirty; });
        else apply();
    }

    void flush() {
        std::lock_guard<std::mutex> l(m);
        q.clear();
        restart = true;
        cv.notify_one();
    }

  private:
    std::mutex m;
    std::condition_variable cv, cv_done;
    std::deque<Frame> q;
    std::thread th;
    ANativeWindow *win = nullptr, *next = nullptr;
    bool dirty = false, restart = false;
    AMediaCodec *codec = nullptr;
    Bytes csd;
    int w = 0, h = 0;
    bool known = false;

    void size(int nw, int nh) {
        if (nw == w && nh == h) return;
        w = nw, h = nh;
        LOG("video %dx%d", w, h);
        emit(MIRROR_SIZE, w, h);
    }

    void close() {
        if (codec) {
            AMediaCodec_stop(codec);
            AMediaCodec_delete(codec);
            codec = nullptr;
        }
        csd.clear();
        w = h = 0;
    }

    void apply() {
        close();
        if (win) ANativeWindow_release(win);
        win = next;
        next = nullptr;
        dirty = false;
        cv_done.notify_all();
    }

    /// Cabeceras (SPS/PPS, y VPS en HEVC) que UxPlay antepone a cada IDR; vacio si no hay.
    static std::vector<Bytes> headers(const Frame &f) {
        std::vector<Bytes> out;
        const Bytes &d = f.data;
        auto head = [&](size_t i) {
            int t = f.hevc ? (d[i] >> 1) & 0x3f : d[i] & 0x1f;
            return f.hevc ? t >= 32 && t <= 34 : t == 7 || t == 8;
        };
        size_t i = 4;
        while (i < d.size() && head(i)) {
            size_t e = i;
            while (e + 4 <= d.size() && !(d[e] == 0 && d[e + 1] == 0 && d[e + 2] == 0 && d[e + 3] == 1)) e++;
            if (e + 4 > d.size()) e = d.size();
            out.emplace_back(d.begin() + (long)i - 4, d.begin() + (long)e);
            i = e + 4;
        }
        return out;
    }

    bool open(const Frame &f, const std::vector<Bytes> &hs) {
        Bytes all;
        for (auto &x : hs) all.insert(all.end(), x.begin(), x.end());
        if (codec && all == csd) return true;
        close();  // empezo la sesion o el iPhone giro: otro tamano
        int sw = 1920, sh = 1080;
        known = !f.hevc && sps_size(hs[0].data() + 4, hs[0].size() - 4, sw, sh);
        const char *mime = f.hevc ? "video/hevc" : "video/avc";
        codec = AMediaCodec_createDecoderByType(mime);
        if (!codec) return false;
        AMediaFormat *fmt = AMediaFormat_new();
        AMediaFormat_setString(fmt, AMEDIAFORMAT_KEY_MIME, mime);
        AMediaFormat_setInt32(fmt, AMEDIAFORMAT_KEY_WIDTH, sw);
        AMediaFormat_setInt32(fmt, AMEDIAFORMAT_KEY_HEIGHT, sh);
        AMediaFormat_setInt32(fmt, "priority", 0);
        if (f.hevc) {
            AMediaFormat_setBuffer(fmt, "csd-0", all.data(), all.size());
        } else {
            AMediaFormat_setBuffer(fmt, "csd-0", hs[0].data(), hs[0].size());
            if (hs.size() > 1) AMediaFormat_setBuffer(fmt, "csd-1", hs[1].data(), hs[1].size());
        }
        media_status_t s = AMediaCodec_configure(codec, fmt, win, nullptr, 0);
        AMediaFormat_delete(fmt);
        if (s == AMEDIA_OK) s = AMediaCodec_start(codec);
        if (s != AMEDIA_OK) {
            ERR("MediaCodec %s: %d", mime, s);
            close();
            return false;
        }
        csd = all;
        LOG("decodificador %s listo", mime);
        if (known) size(sw, sh);
        return true;
    }

    /// Entrega un cuadro. false = el decodificador aun no tiene hueco, reintentar.
    bool feed(const Frame &f) {
        auto hs = headers(f);
        if (!hs.empty() && !open(f, hs)) return true;
        if (!codec) return true;  // sin IDR todavia
        ssize_t i = AMediaCodec_dequeueInputBuffer(codec, 0);
        if (i < 0) return false;
        size_t cap = 0;
        uint8_t *b = AMediaCodec_getInputBuffer(codec, (size_t)i, &cap);
        size_t n = f.data.size();
        if (!b || n > cap) {
            ERR("cuadro de %zu bytes no cabe en %zu", n, cap);
            n = 0;
        } else {
            memcpy(b, f.data.data(), n);
        }
        AMediaCodec_queueInputBuffer(codec, (size_t)i, 0, n, (uint64_t)(f.due / 1000), 0);
        return true;
    }

    void drain(int64_t wait_us) {
        AMediaCodecBufferInfo info;
        ssize_t o = AMediaCodec_dequeueOutputBuffer(codec, &info, wait_us);
        if (o >= 0) {
            int64_t t = info.presentationTimeUs * 1000, now = mono();
            t = std::clamp(t, now, now + 1000 * MS);
            AMediaCodec_releaseOutputBufferAtTime(codec, (size_t)o, t);
        } else if (o == AMEDIACODEC_INFO_OUTPUT_FORMAT_CHANGED) {
            AMediaFormat *f = AMediaCodec_getOutputFormat(codec);
            int32_t l, r, t, b, nw = 0, nh = 0;
            AMediaFormat_getInt32(f, AMEDIAFORMAT_KEY_WIDTH, &nw);
            AMediaFormat_getInt32(f, AMEDIAFORMAT_KEY_HEIGHT, &nh);
            if (AMediaFormat_getInt32(f, "crop-left", &l) && AMediaFormat_getInt32(f, "crop-right", &r) &&
                AMediaFormat_getInt32(f, "crop-top", &t) && AMediaFormat_getInt32(f, "crop-bottom", &b)) {
                nw = r - l + 1;
                nh = b - t + 1;
            }
            AMediaFormat_delete(f);
            if (!known) size(nw, nh);
        }
    }

    void run() {
        pthread_setname_np(pthread_self(), "cast-video");
        std::unique_lock<std::mutex> l(m);
        for (;;) {
            if (dirty) apply();
            if (restart) {
                close();
                restart = false;
            }
            if (!win || (q.empty() && !codec)) {
                cv.wait(l);
                continue;
            }
            bool fed = false;
            if (!q.empty()) {
                Frame f = std::move(q.front());
                q.pop_front();
                l.unlock();
                fed = feed(f);
                l.lock();
                if (!fed && !restart) q.push_front(std::move(f));
            }
            if (codec && !dirty && !restart) {
                l.unlock();
                drain(fed ? 0 : 4000);
                l.lock();
            }
        }
    }
};

// ---------------------------------------------------------------- audio
struct Packet {
    Bytes data;
    int64_t due;
    int ct;
};

class Audio {
  public:
    std::atomic<float> gain{1.0f};

    void push(const audio_decode_struct *a) {
        if (a->data_len <= 0) return;
        std::lock_guard<std::mutex> l(m);
        if (q.size() > 400) q.pop_front();
        q.push_back({Bytes(a->data, a->data + a->data_len), a->ct == 2 ? 0 : due(a->ntp_time_local), a->ct});
        if (!th.joinable()) th = std::thread([this] { run(); });
        cv.notify_one();
    }
    void flush() {
        std::lock_guard<std::mutex> l(m);
        q.clear();
        reset = true;
        cv.notify_one();
    }
    void stop() {
        std::lock_guard<std::mutex> l(m);
        q.clear();
        quit = true;
        cv.notify_one();
    }

  private:
    static constexpr int RATE = 44100;
    std::mutex m;
    std::condition_variable cv;
    std::deque<Packet> q;
    std::thread th;
    bool reset = false, quit = false;

    AAudioStream *out = nullptr;
    int64_t written = 0;
    int played = 0, skipped = 0, padded = 0;
    int64_t drift = 0;
    bool fresh = true, catching = false;
    AMediaCodec *aac = nullptr;
    ALACDecoder *alac = nullptr;
    int ct = 0;
    std::vector<int16_t> pcm;
    std::deque<int64_t> times;  // hora de cada paquete AAC que sigue dentro del decodificador

    void close_codec() {
        if (aac) {
            AMediaCodec_stop(aac);
            AMediaCodec_delete(aac);
            aac = nullptr;
        }
        delete alac;
        alac = nullptr;
        times.clear();
        ct = 0;
    }
    void close_out() {
        if (out) {
            AAudioStream_requestStop(out);
            AAudioStream_close(out);
            out = nullptr;
        }
        written = 0;
        fresh = true;
        catching = false;
    }

    bool open(int type) {
        if (type == ct) return true;
        close_codec();
        if (type == 2) {
            // Cookie ALAC: 352 muestras, 16 bits, 40/10/14, 2 canales, 44100 Hz.
            uint8_t cookie[24] = {0, 0, 1, 0x60, 0, 16, 40, 10, 14, 2, 0, 0xff, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xac, 0x44};
            alac = new ALACDecoder();
            if (alac->Init(cookie, sizeof(cookie)) != 0) return false;
        } else if (type == 4 || type == 8) {
            static const uint8_t eld[] = {0xf8, 0xe8, 0x50, 0x00}, lc[] = {0x12, 0x10};
            aac = AMediaCodec_createDecoderByType("audio/mp4a-latm");
            if (!aac) return false;
            AMediaFormat *f = AMediaFormat_new();
            AMediaFormat_setString(f, AMEDIAFORMAT_KEY_MIME, "audio/mp4a-latm");
            AMediaFormat_setInt32(f, AMEDIAFORMAT_KEY_SAMPLE_RATE, RATE);
            AMediaFormat_setInt32(f, AMEDIAFORMAT_KEY_CHANNEL_COUNT, 2);
            AMediaFormat_setBuffer(f, "csd-0", type == 8 ? eld : lc, type == 8 ? 4 : 2);
            media_status_t s = AMediaCodec_configure(aac, f, nullptr, nullptr, 0);
            AMediaFormat_delete(f);
            if (s == AMEDIA_OK) s = AMediaCodec_start(aac);
            if (s != AMEDIA_OK) {
                ERR("AAC: %d", s);
                close_codec();
                return false;
            }
        }
        ct = type;
        LOG("audio ct=%d", ct);
        return true;
    }

    bool open_out() {
        if (out && AAudioStream_getState(out) != AAUDIO_STREAM_STATE_DISCONNECTED) return true;
        close_out();
        AAudioStreamBuilder *b = nullptr;
        if (AAudio_createStreamBuilder(&b) != AAUDIO_OK) return false;
        AAudioStreamBuilder_setSampleRate(b, RATE);
        AAudioStreamBuilder_setChannelCount(b, 2);
        AAudioStreamBuilder_setFormat(b, AAUDIO_FORMAT_PCM_I16);
        AAudioStreamBuilder_setBufferCapacityInFrames(b, RATE / 4);
        aaudio_result_t r = AAudioStreamBuilder_openStream(b, &out);
        AAudioStreamBuilder_delete(b);
        if (r == AAUDIO_OK) r = AAudioStream_requestStart(out);
        if (r != AAUDIO_OK) {
            ERR("AAudio: %s", AAudio_convertResultToText(r));
            close_out();
            return false;
        }
        return true;
    }

    void write(const int16_t *p, int frames) {
        while (frames > 0) {
            aaudio_result_t n = AAudioStream_write(out, p, frames, 500 * MS);
            if (n <= 0) {
                if (n < 0) close_out();
                return;
            }
            p += n * 2;
            frames -= n;
            written += n;
        }
    }

    void silence(int64_t ns) {
        static const int16_t zero[2 * 1024] = {};
        int64_t n = std::min<int64_t>(ns, 1000 * MS) * RATE / 1000000000LL;
        for (; n > 0 && out; n -= 1024) write(zero, (int)std::min<int64_t>(n, 1024));
    }

    /// Cuando sonara la proxima muestra que se escriba.
    int64_t next_time() {
        int64_t pos, t;
        if (AAudioStream_getTimestamp(out, CLOCK_MONOTONIC, &pos, &t) == AAUDIO_OK)
            return std::max(t + (written - pos) * 1000000000LL / RATE, mono());
        return mono() + (written - AAudioStream_getFramesRead(out)) * 1000000000LL / RATE + 60 * MS;
    }

    void play(int16_t *p, int frames, int64_t at) {
        if (frames <= 0 || !open_out()) return;
        if (at) {
            // La posicion que da el hardware baila decenas de ms: se corrige segun la media, no por una lectura.
            int64_t now = next_time() - at, block = frames * 1000000000LL / RATE;
            drift = fresh ? now : drift + (now - drift) / 12;
            fresh = false;
            if (drift > 60 * MS) catching = true;
            if (drift < 10 * MS) catching = false;
            if (catching) {  // vamos tarde: se saltan bloques hasta alcanzar la imagen
                drift -= block;
                skipped++;
                return;
            }
            if (drift < -60 * MS) {
                silence(-drift);
                drift = 0;
                padded++;
            }
        } else if (next_time() - mono() < 30 * MS) {
            silence(200 * MS);  // solo musica: colchon contra cortes
        }
        if (!out) return;
        float g = gain;
        if (g < 0.999f)
            for (int i = 0; i < frames * 2; i++) p[i] = (int16_t)(p[i] * g);
        write(p, frames);
        if (++played % 900 == 0) LOG("audio: %d bloques, %d saltados, %d pausas, desfase %lld ms", played, skipped, padded, (long long)(drift / MS));
    }

    void drain(int64_t wait_us) {
        AMediaCodecBufferInfo info;
        ssize_t o;
        while ((o = AMediaCodec_dequeueOutputBuffer(aac, &info, wait_us)) != AMEDIACODEC_INFO_TRY_AGAIN_LATER) {
            wait_us = 0;
            if (o < 0) continue;
            size_t cap;
            uint8_t *b = AMediaCodec_getOutputBuffer(aac, (size_t)o, &cap);
            int64_t at = info.presentationTimeUs * 1000;
            pcm.assign((int16_t *)(b + info.offset), (int16_t *)(b + info.offset + info.size));
            AMediaCodec_releaseOutputBuffer(aac, (size_t)o, false);
            play(pcm.data(), (int)pcm.size() / 2, at);
        }
    }

    void decode(Packet &p) {
        if (!open(p.ct)) return;
        if (alac) {
            BitBuffer bits;
            BitBufferInit(&bits, p.data.data(), (uint32_t)p.data.size());
            pcm.resize(4096 * 2);
            uint32_t n = 0;
            if (alac->Decode(&bits, (uint8_t *)pcm.data(), 352, 2, &n) == 0) play(pcm.data(), (int)n, 0);
        } else if (aac) {
            ssize_t i = AMediaCodec_dequeueInputBuffer(aac, 10000);
            if (i >= 0) {
                size_t cap;
                uint8_t *b = AMediaCodec_getInputBuffer(aac, (size_t)i, &cap);
                size_t n = std::min(cap, p.data.size());
                memcpy(b, p.data.data(), n);
                AMediaCodec_queueInputBuffer(aac, (size_t)i, 0, n, (uint64_t)(p.due / 1000), 0);
            }
            drain(2000);
        }
    }

    void run() {
        pthread_setname_np(pthread_self(), "cast-audio");
        std::unique_lock<std::mutex> l(m);
        for (;;) {
            if (quit || reset) {
                bool q_ = quit;
                quit = reset = false;
                l.unlock();
                close_codec();
                if (q_) {
                    if (played) LOG("audio: %d bloques, %d saltados, %d pausas", played, skipped, padded);
                    played = skipped = padded = 0;
                    close_out();
                }
                l.lock();
            }
            if (q.empty()) {
                cv.wait(l);
                continue;
            }
            Packet p = std::move(q.front());
            q.pop_front();
            l.unlock();
            decode(p);
            l.lock();
        }
    }
};

static Video &video() {
    static Video *v = new Video();  // nunca se destruye: sus hilos viven lo que el proceso
    return *v;
}
static Audio &audio() {
    static Audio *a = new Audio();
    return *a;
}

// ---------------------------------------------------------------- servidor
static struct {
    raop_t *raop;
    dnssd_t *dns;
    std::mutex m;
    std::condition_variable cv;
    std::thread ctl;
    bool running, reset_httpd, drop_conns;
    std::atomic<int> conns;
    std::atomic<bool> mirroring, music;
    std::atomic<int64_t> beat;
    std::atomic<double> dur, pos, volume;
    std::atomic<float> rate;
    std::atomic<bool> finished;
} S;

static void wake(bool httpd) {
    std::lock_guard<std::mutex> l(S.m);
    (httpd ? S.reset_httpd : S.drop_conns) = true;
    S.cv.notify_one();
}

static void end_media() {
    if (S.mirroring.exchange(false)) {
        video().flush();
        emit(MIRROR_STOP);
    }
    if (S.music.exchange(false)) emit(AUDIO_STOP);
}

static void control() {
    std::unique_lock<std::mutex> l(S.m);
    while (S.running) {
        S.cv.wait_for(l, std::chrono::seconds(2), [] { return !S.running || S.reset_httpd || S.drop_conns; });
        if (!S.running) break;
        // El iPhone late cada 2 s; si calla, se fue de la red sin despedirse.
        if (S.mirroring && S.beat && mono() - S.beat > 20000 * MS) S.reset_httpd = true;
        bool h = S.reset_httpd, d = S.drop_conns;
        S.reset_httpd = S.drop_conns = false;
        if (!h && !d) continue;
        l.unlock();
        if (h) {
            LOG("reinicio de conexiones");
            raop_stop_httpd(S.raop);
            S.beat = 0;
            end_media();
            audio().stop();
            unsigned short port = raop_get_port(S.raop);
            raop_start_httpd(S.raop, &port);
            raop_set_port(S.raop, port);
        } else {
            raop_remove_known_connections(S.raop);
        }
        l.lock();
    }
}

static raop_callbacks_t callbacks() {
    raop_callbacks_t c;
    memset(&c, 0, sizeof(c));
    c.conn_init = [](void *) { S.conns++; };
    c.conn_destroy = [](void *) {
        if (--S.conns <= 0) {
            S.conns = 0;
            end_media();
            audio().stop();
        }
    };
    c.conn_feedback = [](void *) { S.beat = mono(); };
    c.conn_reset = [](void *, int why) {
        LOG("conexion perdida (%d)", why);
        wake(true);
    };
    c.audio_process = [](void *, raop_ntp_t *, audio_decode_struct *a) { audio().push(a); };
    c.video_process = [](void *, raop_ntp_t *, video_decode_struct *v) { video().push(v); };
    c.audio_flush = [](void *) { audio().flush(); };
    c.video_flush = [](void *) {};
    c.video_pause = [](void *) {};
    c.video_resume = [](void *) {};
    c.video_set_codec_and_size = [](void *, video_codec_t codec, unsigned short sw, unsigned short sh, unsigned short, unsigned short,
                                    unsigned short, unsigned short) {
        LOG("duplicacion %s, origen %dx%d", codec == VIDEO_CODEC_H265 ? "h265" : "h264", sw, sh);
        sync_reset();
        video().flush();
        S.beat = 0;
        S.mirroring = true;
        emit(MIRROR_START);
        return 0;
    };
    c.audio_set_client_volume = [](void *) { return (double)S.volume; };
    c.audio_set_volume = [](void *, float v) {
        // AirPlay: de -30 a 0 dB, -144 es silencio.
        S.volume = v;
        float g = v <= -30.0f ? 0.0f : std::pow(10.0f, std::min(v, 0.0f) / 20.0f);
        audio().gain = g;
        emit(VOLUME, g);
    };
    c.audio_get_format = [](void *, unsigned char *ct, unsigned short *, bool *screen, bool *, uint64_t *) {
        LOG("audio ct=%d pantalla=%d", *ct, *screen);
        audio().flush();
        if (*ct == 2 && !S.mirroring && !S.music.exchange(true)) emit(AUDIO_START);
    };
    c.audio_set_metadata = [](void *, const void *buf, int len) {
        // Lista DMAP: etiqueta de 4 letras, longitud de 4 bytes y valor.
        const uint8_t *p = (const uint8_t *)buf, *e = p + len;
        std::string title, artist;
        if (len < 8 || memcmp(p, "mlit", 4)) return;
        for (p += 8; e - p >= 8;) {
            uint32_t n = (uint32_t)p[4] << 24 | p[5] << 16 | p[6] << 8 | p[7];
            if (n > (size_t)(e - p - 8)) break;
            if (!memcmp(p, "minm", 4)) title.assign((const char *)p + 8, n);
            if (!memcmp(p, "asar", 4)) artist.assign((const char *)p + 8, n);
            p += 8 + n;
        }
        emit(META, 0, 0, title + "\n" + artist);
    };
    c.audio_set_coverart = [](void *, const void *buf, int len) {
        if (!buf || len <= 0) return;
        JNIEnv *e = env();
        jbyteArray a = e->NewByteArray(len);
        if (!a) return;
        e->SetByteArrayRegion(a, 0, len, (const jbyte *)buf);
        e->CallStaticVoidMethod(g_cls, g_cover, a);
        if (e->ExceptionCheck()) e->ExceptionClear();
        e->DeleteLocalRef(a);
    };
    c.audio_stop_coverart_rendering = [](void *) {};
    c.audio_set_progress = [](void *, uint32_t *, uint32_t *, uint32_t *) {};
    c.report_client_request = [](void *, char *, char *model, char *, bool *admit) {
        LOG("cliente %s", model ? model : "?");
        *admit = true;
    };
    c.display_pin = [](void *, char *) {};
    c.register_client = [](void *, const char *, const char *, const char *) {};
    c.check_register = [](void *, const char *) { return true; };
    c.passwd = [](void *, int *len) -> const char * {
        *len = 0;
        return nullptr;
    };
    c.export_dacp = [](void *, const char *, const char *) {};
    c.get_custom_profile = [](void *, const char **p) { *p = nullptr; };
    c.video_reset = [](void *, reset_type_t t) {
        LOG("video_reset %d", t);
        switch (t) {
        case RESET_TYPE_ON_VIDEO_PLAY: return;
        case RESET_TYPE_RTP_SHUTDOWN:
        case RESET_TYPE_RTP_TO_HLS_TEARDOWN: end_media(); return;
        case RESET_TYPE_HLS_SHUTDOWN:
            emit(URL_STOP);
            raop_destroy_airplay_video(S.raop, -1);
            raop_remove_hls_connections(S.raop);
            return;
        case RESET_TYPE_NOHOLD:
            raop_destroy_airplay_video(S.raop, -1);
            [[fallthrough]];
        case RESET_TYPE_HLS_EOS:
            emit(URL_STOP);
            end_media();
            wake(false);
        }
    };
    c.on_video_play = [](void *, const char *url, const float start) {
        S.pos = -1, S.dur = 0, S.rate = 1, S.finished = false;
        end_media();
        emit(URL_PLAY, start, 0, url);
    };
    c.on_video_scrub = [](void *, const float p) { emit(URL_SEEK, p); };
    c.on_video_rate = [](void *, const float r) { emit(URL_RATE, r); };
    c.on_video_stop = [](void *) { emit(URL_STOP); };
    c.on_video_playlist_remove = [](void *) {
        emit(URL_RATE, 0);
        return (float)std::max<double>(S.pos, 0);
    };
    c.on_video_acquire_playback_info = [](void *, playback_info_t *i) {
        bool end = S.finished;
        i->duration = end ? -1.0 : (double)S.dur;
        i->position = end ? -1.0 : (double)S.pos;
        i->seek_start = 0;
        i->seek_duration = S.dur;
        i->rate = S.rate;
        i->ready_to_play = i->playback_likely_to_keep_up = i->playback_buffer_full = true;
        i->playback_buffer_empty = false;
    };
    return c;
}

static char g_host[32] = "tvcast";
extern "C" int cast_hostname(char *out, size_t n) {
    snprintf(out, n, "%s", g_host);
    return 0;
}

static std::string str(JNIEnv *e, jstring s) {
    const char *c = e->GetStringUTFChars(s, nullptr);
    std::string r = c ? c : "";
    if (c) e->ReleaseStringUTFChars(s, c);
    return r;
}

static void stop_server() {
    {
        std::lock_guard<std::mutex> l(S.m);
        S.running = false;
        S.cv.notify_one();
    }
    if (S.ctl.joinable()) S.ctl.join();
    if (S.dns) dnssd_unregister(S.dns);
    if (S.raop) raop_destroy(S.raop);
    if (S.dns) dnssd_destroy(S.dns);
    S.raop = nullptr;
    S.dns = nullptr;
    S.conns = 0;
    end_media();
    audio().stop();
}

#define JNI(ret, name) extern "C" JNIEXPORT ret JNICALL Java_dev_emi_cast_Air_##name

JNI(jint, start)(JNIEnv *e, jclass, jstring name, jbyteArray mac, jstring key, jint w, jint h, jint fps, jboolean hevc) {
    stop_server();
    std::string n = str(e, name), k = str(e, key);
    char hw[6];
    e->GetByteArrayRegion(mac, 0, 6, (jbyte *)hw);
    char id[18];
    snprintf(id, sizeof(id), "%02x:%02x:%02x:%02x:%02x:%02x", (uint8_t)hw[0], (uint8_t)hw[1], (uint8_t)hw[2], (uint8_t)hw[3], (uint8_t)hw[4],
             (uint8_t)hw[5]);
    snprintf(g_host, sizeof(g_host), "tvcast-%02x%02x%02x", (uint8_t)hw[3], (uint8_t)hw[4], (uint8_t)hw[5]);
    int err = 0;
    S.dns = dnssd_init(n.c_str(), (int)n.size(), hw, 6, 0, &err);
    if (err || !S.dns) return -1;
    dnssd_set_airplay_features(S.dns, 0, 1);  // video por enlace
    dnssd_set_airplay_features(S.dns, 4, 1);  // HLS
    dnssd_set_airplay_features(S.dns, 42, hevc);  // duplicacion 4K en h265
    raop_callbacks_t c = callbacks();
    S.raop = raop_init(&c);
    if (!S.raop) return -2;
    raop_set_log_callback(
        S.raop, [](void *, int level, const char *msg) { if (level <= LOGGER_INFO) __android_log_write(level <= LOGGER_ERR ? ANDROID_LOG_ERROR : ANDROID_LOG_INFO, "airplay", msg); },
        nullptr);
    raop_set_log_level(S.raop, LOGGER_INFO);
    if (raop_init2(S.raop, 1, id, k.c_str())) return -3;
    raop_set_plist(S.raop, "width", w);
    raop_set_plist(S.raop, "height", h);
    raop_set_plist(S.raop, "refreshRate", 60);
    raop_set_plist(S.raop, "maxFPS", fps);
    raop_set_plist(S.raop, "hls", 1);
    raop_set_lang(S.raop, "", "", "es");
    unsigned short tcp[3] = {7100, 7000, 0}, udp[3] = {7010, 7011, 6011}, port = 7000;
    raop_set_tcp_ports(S.raop, tcp);
    raop_set_udp_ports(S.raop, udp);
    if (raop_start_httpd(S.raop, &port) < 0) return -4;
    raop_set_port(S.raop, port);
    raop_set_dnssd(S.raop, S.dns);
    if ((err = dnssd_register_raop(S.dns, port)) || (err = dnssd_register_airplay(S.dns, port))) {
        ERR("mDNS: %d", err);
        return -5;
    }
    S.running = true;
    S.ctl = std::thread(control);
    LOG("AirPlay \"%s\" en el puerto %d, %dx%d", n.c_str(), port, w, h);
    return port;
}

JNI(void, stop)(JNIEnv *, jclass) { stop_server(); }

/// El usuario salio de la pantalla: se corta al iPhone.
JNI(void, kick)(JNIEnv *, jclass) { wake(true); }

JNI(void, surface)(JNIEnv *e, jclass, jobject s) { video().window(s ? ANativeWindow_fromSurface(e, s) : nullptr); }

JNI(void, playback)(JNIEnv *, jclass, jdouble dur, jdouble pos, jfloat rate, jboolean finished) {
    S.dur = dur, S.pos = pos, S.rate = rate, S.finished = finished;
}

JNIEXPORT jint JNI_OnLoad(JavaVM *vm, void *) {
    g_vm = vm;
    JNIEnv *e;
    if (vm->GetEnv((void **)&e, JNI_VERSION_1_6) != JNI_OK) return -1;
    g_cls = (jclass)e->NewGlobalRef(e->FindClass("dev/emi/cast/Air"));
    g_event = e->GetStaticMethodID(g_cls, "event", "(IDD[B)V");
    g_cover = e->GetStaticMethodID(g_cls, "cover", "([B)V");
    return JNI_VERSION_1_6;
}
