package dev.emi.cast;

import android.os.Handler;
import android.os.Looper;
import android.view.Surface;
import java.nio.charset.StandardCharsets;

/** Puente con libcast.so (receptor AirPlay). Los avisos llegan desde hilos nativos y pasan al principal. */
final class Air {
    static final int MIRROR_START = 1, MIRROR_SIZE = 2, MIRROR_STOP = 3, URL_PLAY = 4, URL_SEEK = 5, URL_RATE = 6, URL_STOP = 7,
            VOLUME = 8, AUDIO_START = 9, AUDIO_STOP = 10, META = 11;

    interface Listener {
        void onAir(int what, double a, double b, String s);
        void onCover(byte[] jpeg);
    }

    static volatile Listener listener;
    private static final Handler MAIN = new Handler(Looper.getMainLooper());

    static { System.loadLibrary("cast"); }

    static native int start(String name, byte[] mac, String keyFile, int width, int height, int fps, boolean hevc);
    static native void stop();
    static native void kick();
    /** Al pasar null no vuelve hasta que el decodificador suelta la superficie. */
    static native void surface(Surface s);
    /** Estado del reproductor que se cuenta al iPhone. */
    static native void playback(double duration, double position, float rate, boolean finished);

    static void event(int what, double a, double b, byte[] text) {
        String s = new String(text, StandardCharsets.UTF_8);
        MAIN.post(() -> { Listener l = listener; if (l != null) l.onAir(what, a, b, s); });
    }

    static void cover(byte[] jpeg) {
        MAIN.post(() -> { Listener l = listener; if (l != null) l.onCover(jpeg); });
    }

    private Air() {}
}
