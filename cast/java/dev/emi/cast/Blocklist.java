package dev.emi.cast;

import android.content.Context;
import android.util.Log;
import java.io.DataInputStream;
import java.nio.ByteBuffer;
import java.util.Arrays;

/** Dominios de anuncios y rastreo (assets/block.bin: FNV-1a de 64 bits, ordenados). Unos 750 KB en memoria. */
final class Blocklist {
    private static long[] set;

    static synchronized void load(Context c) {
        if (set != null) return;
        try (DataInputStream in = new DataInputStream(c.getAssets().open("block.bin"))) {
            byte[] b = new byte[in.readInt() * 8];
            in.readFully(b);
            long[] v = new long[b.length / 8];
            ByteBuffer.wrap(b).asLongBuffer().get(v);
            set = v;
        } catch (Exception e) {
            Log.w(CastService.TAG, "sin lista de bloqueo", e);
            set = new long[0];
        }
    }

    /** Bloquea el dominio y todos sus subdominios. */
    static boolean blocked(String host) {
        long[] s = set;
        if (host == null || s == null) return false;
        host = host.toLowerCase();
        while (host.indexOf('.') > 0) {
            if (Arrays.binarySearch(s, hash(host)) >= 0) return true;
            host = host.substring(host.indexOf('.') + 1);
        }
        return false;
    }

    private static long hash(String s) {
        long h = 0xcbf29ce484222325L;
        for (int i = 0; i < s.length(); i++) h = (h ^ s.charAt(i)) * 0x100000001b3L;
        return h;
    }

    private Blocklist() {}
}
