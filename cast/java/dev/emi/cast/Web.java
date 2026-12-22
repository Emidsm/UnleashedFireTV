package dev.emi.cast;

import android.content.Context;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import java.io.BufferedInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.URLDecoder;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;
import java.util.Map;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import org.json.JSONObject;

/** Web minima para mandar enlaces y controlar la reproduccion desde el movil. */
final class Web extends Thread {
    static final int PORT = 8099;
    private static final Pattern LINK = Pattern.compile("https?://[^\\s\"<>]+", Pattern.CASE_INSENSITIVE);
    private final Context ctx;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final ThreadPoolExecutor pool = new ThreadPoolExecutor(3, 3, 10, TimeUnit.SECONDS, new LinkedBlockingQueue<>(16), new ThreadPoolExecutor.DiscardPolicy());
    private volatile ServerSocket server;

    Web(Context c) { super("web"); ctx = c; }

    void close() {
        try { if (server != null) server.close(); } catch (IOException ignored) {}
        pool.shutdownNow();
        interrupt();
    }

    @Override public void run() {
        try {
            server = new ServerSocket(PORT);
            while (true) {
                Socket s = server.accept();
                s.setSoTimeout(5000);
                pool.execute(() -> { try (Socket c = s) { serve(c); } catch (Exception e) { Log.d(CastService.TAG, "web: " + e); } });
            }
        } catch (IOException e) {
            Log.i(CastService.TAG, "web cerrada: " + e);
        }
    }

    private void serve(Socket s) throws Exception {
        InputStream in = new BufferedInputStream(s.getInputStream());
        String[] req = line(in).split(" ");
        if (req.length < 2) return;
        Map<String, String> head = new HashMap<>();
        for (String l; !(l = line(in)).isEmpty() && head.size() < 60; ) {
            int c = l.indexOf(':');
            if (c > 0) head.put(l.substring(0, c).trim().toLowerCase(), l.substring(c + 1).trim());
        }
        // Solo por direccion IP: corta el DNS rebinding. Y un POST de otra web no se atiende.
        String host = head.containsKey("host") ? head.get("host") : "", origin = head.get("origin");
        boolean post = req[0].equals("POST");
        if (!host.matches("[0-9.]+(:\\d+)?") || post && origin != null && !origin.equals("http://" + host)) {
            send(s, 403, "text/plain", "no permitido");
            return;
        }
        int q = req[1].indexOf('?');
        String path = q < 0 ? req[1] : req[1].substring(0, q), args = q < 0 ? "" : req[1].substring(q + 1);
        if (post) {
            int n = 0;
            try { n = Math.min(Integer.parseInt(String.valueOf(head.get("content-length"))), 16384); } catch (NumberFormatException ignored) {}
            byte[] b = new byte[n];
            for (int k = 0, r; k < n && (r = in.read(b, k, n - k)) > 0; k += r);
            args += "&" + new String(b, StandardCharsets.UTF_8);
        }
        switch (path) {
            case "/": send(s, 200, "text/html; charset=utf-8", asset()); break;
            case "/play": {  // tambien por GET: atajo de iOS y marcador del navegador
                Matcher m = LINK.matcher(raw(args));
                boolean ok = m.find();
                if (ok) {
                    String url = m.group();
                    main.post(() -> CastService.play(ctx, url, 0, false));
                }
                if (post) send(s, ok ? 200 : 400, "application/json", "{\"ok\":" + ok + "}");
                else redirect(s, ok ? "/?ok" : "/?mal");
                break;
            }
            case "/ctl": {
                if (!post) { send(s, 405, "text/plain", ""); break; }
                Map<String, String> a = form(args);
                main.post(() -> {
                    PlayerActivity p = PlayerActivity.current;
                    if (p != null) p.control(String.valueOf(a.get("c")), a.get("v"));
                });
                send(s, 200, "application/json", "{}");
                break;
            }
            case "/state": {
                JSONObject o = PlayerActivity.state;
                send(s, 200, "application/json", o.put("tv", CastService.name).toString());
                break;
            }
            default: send(s, 404, "text/plain", "");
        }
    }

    /** El enlace puede llegar sin codificar (con sus propios &), asi que se toma todo lo que sigue a url=. */
    private static String raw(String args) throws Exception {
        int i = args.indexOf("url=");
        if (i < 0) return "";
        String v = args.substring(i + 4);
        return v.regionMatches(true, 0, "http://", 0, 7) || v.regionMatches(true, 0, "https://", 0, 8) ? v : URLDecoder.decode(v, "UTF-8");
    }

    private static Map<String, String> form(String s) throws Exception {
        Map<String, String> m = new HashMap<>();
        for (String p : s.split("&")) {
            int e = p.indexOf('=');
            if (e > 0) m.put(p.substring(0, e), URLDecoder.decode(p.substring(e + 1), "UTF-8"));
        }
        return m;
    }

    private static String line(InputStream in) throws IOException {
        ByteArrayOutputStream b = new ByteArrayOutputStream();
        for (int c; (c = in.read()) >= 0 && c != '\n' && b.size() < 16384; ) if (c != '\r') b.write(c);
        return new String(b.toByteArray(), StandardCharsets.UTF_8);
    }

    private String asset() throws IOException {
        try (InputStream in = ctx.getAssets().open("index.html")) {
            byte[] b = new byte[in.available()];
            int n = in.read(b);
            return new String(b, 0, n, StandardCharsets.UTF_8);
        }
    }

    private static void redirect(Socket s, String to) throws IOException {
        s.getOutputStream().write(("HTTP/1.1 303 See Other\r\nLocation: " + to + "\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").getBytes());
    }

    private static void send(Socket s, int code, String type, String body) throws IOException {
        byte[] b = body.getBytes(StandardCharsets.UTF_8);
        OutputStream o = s.getOutputStream();
        o.write(("HTTP/1.1 " + code + " .\r\nContent-Type: " + type + "\r\nContent-Length: " + b.length
                + "\r\nCache-Control: no-store\r\nX-Frame-Options: DENY\r\nConnection: close\r\n\r\n").getBytes());
        o.write(b);
        o.flush();
    }
}
