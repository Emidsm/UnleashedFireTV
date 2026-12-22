package dev.emi.cast;

import android.annotation.SuppressLint;
import android.content.Context;
import android.net.Uri;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.view.MotionEvent;
import android.view.ViewGroup;
import android.webkit.CookieManager;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import java.io.BufferedReader;
import java.io.ByteArrayInputStream;
import java.io.InputStreamReader;
import java.net.HttpURLConnection;
import java.net.URL;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * Encuentra el video que hay detras de un enlace. Si ya es un video, lo devuelve; si es una pagina,
 * la abre oculta, corta los anuncios, pulsa reproducir y mira que video pide.
 */
final class Finder {
    static final String UA = "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/138.0.0.0 Mobile Safari/537.36";
    private static final long LIMIT = 45000, SETTLE = 3000;

    static final class Hit {
        final String url;
        final Map<String, String> headers;
        String mime;
        int score;
        Hit(String url, Map<String, String> headers) { this.url = url; this.headers = headers; }
    }

    interface Done {
        void found(List<Hit> hits);
        void failed(String why);
        void status(String s);
    }

    private final Context ctx;
    private final ViewGroup parent;
    private final Done done;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final Map<String, Hit> hits = new LinkedHashMap<>();
    private WebView web;
    private String pageHost = "";
    private boolean over, settling;

    Finder(Context ctx, ViewGroup parent, Done done) { this.ctx = ctx; this.parent = parent; this.done = done; }

    void start(String url) {
        done.status("Abriendo el enlace…");
        new Thread(() -> {
            Blocklist.load(ctx);
            Hit h = new Hit(url, new HashMap<>());
            h.headers.put("User-Agent", UA);
            String type = probe(h);
            main.post(() -> {
                if (over) return;
                if (h.mime != null) finish(Collections.singletonList(h));
                else if (type == null) fail("No se pudo abrir el enlace");
                else if (type.equals("http 404") || type.equals("http 410")) fail("Ese enlace ya no existe");
                else page(url);
            });
        }, "sonda").start();
    }

    void cancel() {
        over = true;
        main.removeCallbacksAndMessages(null);
        close();
    }

    private void close() {
        if (web == null) return;
        parent.removeView(web);
        web.stopLoading();
        web.destroy();
        web = null;
    }

    private void fail(String why) { cancel(); done.failed(why); }
    private void finish(List<Hit> list) { cancel(); done.found(list); }

    /** Pide el principio del enlace, anota el formato en h.mime y puntua. Devuelve el Content-Type, "http NNN" si el servidor lo niega o null si falla. */
    static String probe(Hit h) {
        HttpURLConnection c = null;
        try {
            String at = h.url;
            for (int hop = 0; hop < 6; hop++) {
                c = (HttpURLConnection) new URL(at).openConnection();
                c.setConnectTimeout(8000);
                c.setReadTimeout(8000);
                c.setInstanceFollowRedirects(false);
                for (Map.Entry<String, String> e : h.headers.entrySet()) c.setRequestProperty(e.getKey(), e.getValue());
                c.setRequestProperty("Range", "bytes=0-65535");
                int code = c.getResponseCode();
                String loc = c.getHeaderField("Location");
                if (code < 300 || code >= 400 || loc == null) break;
                at = new URL(new URL(at), loc).toString();
                if (!at.startsWith("http")) return null;
                c.disconnect();
            }
            if (c.getResponseCode() >= 400) return "http " + c.getResponseCode();
            String type = c.getContentType() == null ? "" : c.getContentType().toLowerCase();
            String path = Uri.parse(at).getPath() == null ? "" : Uri.parse(at).getPath().toLowerCase();
            if (type.startsWith("text/html")) return type;
            BufferedReader in = new BufferedReader(new InputStreamReader(c.getInputStream(), "ISO-8859-1"));
            in.mark(16);
            char[] head = new char[7];
            int n = in.read(head);
            in.reset();
            if (type.contains("mpegurl") || n == 7 && new String(head).equals("#EXTM3U")) {
                h.mime = "application/x-mpegURL";
                double total = 0;
                boolean live = true;
                h.score = 40;
                for (String l; (l = in.readLine()) != null; ) {
                    if (l.startsWith("#EXT-X-STREAM-INF")) { h.score = 100; return type; }  // lista maestra: todas las calidades
                    if (l.startsWith("#EXT-X-ENDLIST")) live = false;
                    if (l.startsWith("#EXTINF:")) try { total += Double.parseDouble(l.substring(8).split(",")[0].trim()); } catch (NumberFormatException ignored) {}
                }
                if (total > 90) h.score = 80;
                else if (live) h.score = 60;
            } else if (type.contains("dash+xml") || path.endsWith(".mpd")) {
                h.mime = "application/dash+xml";
                h.score = 90;
            } else if (type.startsWith("video/") || type.startsWith("audio/") || path.matches(".*\\.(mp4|m4v|mkv|webm|mov|mp3|m4a|avi|ts)")) {
                h.mime = "";  // lo reconoce el reproductor por su contenido
                String range = c.getHeaderField("Content-Range");
                long size = c.getContentLengthLong();
                if (range != null && range.matches(".*/\\d+")) size = Long.parseLong(range.substring(range.indexOf('/') + 1));
                // Los anuncios en mp4 pesan poco; una pelicula, no.
                h.score = size > 30_000_000 ? 70 : size > 6_000_000 ? 50 : 20;
            }
            return type;
        } catch (Exception e) {
            return null;
        } finally {
            if (c != null) c.disconnect();
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    private void page(String url) {
        done.status("Buscando el video en la página…");
        pageHost = site(Uri.parse(url).getHost());
        web = new WebView(ctx);
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setMediaPlaybackRequiresUserGesture(false);
        s.setSupportMultipleWindows(true);
        s.setAllowFileAccess(false);
        s.setAllowContentAccess(false);
        s.setMixedContentMode(WebSettings.MIXED_CONTENT_ALWAYS_ALLOW);
        s.setLoadsImagesAutomatically(false);
        s.setUserAgentString(UA);
        CookieManager.getInstance().setAcceptThirdPartyCookies(web, true);
        web.setFocusable(false);
        web.setWebChromeClient(new WebChromeClient() {
            @Override public boolean onCreateWindow(WebView v, boolean dialog, boolean gesture, android.os.Message m) { return false; }
            @Override public boolean onJsAlert(WebView v, String u, String m, android.webkit.JsResult r) { r.cancel(); return true; }
            @Override public boolean onJsConfirm(WebView v, String u, String m, android.webkit.JsResult r) { r.cancel(); return true; }
            @Override public boolean onJsPrompt(WebView v, String u, String m, String d, android.webkit.JsPromptResult r) { r.cancel(); return true; }
            @Override public boolean onJsBeforeUnload(WebView v, String u, String m, android.webkit.JsResult r) { r.confirm(); return true; }
        });
        web.setWebViewClient(new WebViewClient() {
            @Override public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) {
                Uri u = r.getUrl();
                boolean http = "http".equals(u.getScheme()) || "https".equals(u.getScheme());
                if (!http || Blocklist.blocked(u.getHost())) return true;
                // Una pulsacion que lleva a otro sitio es casi siempre un anuncio.
                return r.isForMainFrame() && !r.isRedirect() && !site(u.getHost()).equals(pageHost);
            }
            @Override public WebResourceResponse shouldInterceptRequest(WebView v, WebResourceRequest r) {
                if (Blocklist.blocked(r.getUrl().getHost()))
                    return new WebResourceResponse("text/plain", "utf-8", new ByteArrayInputStream(new byte[0]));
                look(r);
                return null;
            }
            @Override public void onPageStarted(WebView v, String u, android.graphics.Bitmap b) {
                String h = Uri.parse(u).getHost();
                if (h != null) pageHost = site(h);
            }
            @Override public boolean onRenderProcessGone(WebView v, android.webkit.RenderProcessGoneDetail d) {
                fail("La página necesita más memoria de la que tiene la tele");
                return true;
            }
        });
        parent.addView(web, 0, new ViewGroup.LayoutParams(-1, -1));
        web.loadUrl(url);
        for (int i = 0; i < 8; i++) main.postDelayed(this::poke, 4000 + i * 4500L);
        main.postDelayed(() -> fail("No encontré ningún video en esa página"), LIMIT);
    }

    /** example.co.uk y www.example.co.uk cuentan como el mismo sitio. */
    private static String site(String host) {
        if (host == null) return "";
        String[] p = host.toLowerCase().split("\\.");
        int n = p.length >= 3 && p[p.length - 1].length() == 2 && p[p.length - 2].length() <= 3 ? 3 : 2;
        StringBuilder b = new StringBuilder();
        for (int i = Math.max(0, p.length - n); i < p.length; i++) b.append('.').append(p[i]);
        return b.toString();
    }

    /** Corre en hilos de WebView. */
    private void look(WebResourceRequest r) {
        String url = r.getUrl().toString(), path = String.valueOf(r.getUrl().getPath()).toLowerCase();
        boolean list = path.contains(".m3u8") || path.endsWith(".mpd") || path.endsWith("/master.txt");
        boolean file = path.matches(".*\\.(mp4|m4v|webm|mkv|mov)/?");
        if (!list && !file || !url.startsWith("http")) return;
        Map<String, String> h = new HashMap<>();
        h.put("User-Agent", UA);
        for (Map.Entry<String, String> e : r.getRequestHeaders().entrySet())
            if (e.getKey().equalsIgnoreCase("Referer") || e.getKey().equalsIgnoreCase("Origin")) h.put(e.getKey(), e.getValue());
        String cookie = CookieManager.getInstance().getCookie(url);
        if (cookie != null) h.put("Cookie", cookie);
        main.post(() -> {
            if (over || hits.containsKey(url) || hits.size() > 40) return;
            hits.put(url, new Hit(url, h));
            if (!settling) {
                settling = true;
                main.postDelayed(this::choose, SETTLE);
            }
        });
    }

    /** Descarga la cabecera de cada candidato y se queda con el mejor. */
    private void choose() {
        settling = false;
        List<Hit> todo = new ArrayList<>(hits.values());
        done.status("Comprobando el video…");
        new Thread(() -> {
            List<Hit> ok = new ArrayList<>();
            for (Hit h : todo) {
                if (h.mime == null) probe(h);
                if (h.mime != null) ok.add(h);
            }
            Collections.sort(ok, (a, b) -> b.score - a.score);
            main.post(() -> {
                if (over) return;
                // Solo algo corto: probablemente un anuncio previo. Se sigue mirando hasta el limite.
                if (!ok.isEmpty() && ok.get(0).score >= 40) finish(ok);
                else if (hits.size() > todo.size()) { settling = true; choose(); }
                else if (!ok.isEmpty()) main.postDelayed(() -> finish(ok), 12000);
            });
        }, "candidatos").start();
    }

    /** Intenta reproducir y pulsa en el centro del reproductor, que puede estar en un iframe ajeno. */
    private void poke() {
        if (web == null || !hits.isEmpty()) return;
        web.evaluateJavascript("(function(){var best=null,a=0;document.querySelectorAll('video,iframe').forEach(function(e){"
                + "if(e.tagName=='VIDEO'){e.muted=true;try{e.play().catch(function(){})}catch(x){}}"
                + "var r=e.getBoundingClientRect(),s=r.width*r.height;if(s>a){a=s;best=e}});"
                + "if(!best||a<20000)return '';best.scrollIntoView({block:'center'});var r=best.getBoundingClientRect();"
                + "return ((r.left+r.width/2)/innerWidth)+' '+((r.top+r.height/2)/innerHeight)})()", v -> {
            if (web == null || v == null) return;
            String[] p = v.replace("\"", "").split(" ");
            if (p.length != 2) return;
            try {
                float x = Float.parseFloat(p[0]) * web.getWidth(), y = Float.parseFloat(p[1]) * web.getHeight();
                long t = SystemClock.uptimeMillis();
                for (int a : new int[] {MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP}) {
                    MotionEvent e = MotionEvent.obtain(t, t + (a == MotionEvent.ACTION_UP ? 60 : 0), a, x, y, 0);
                    web.dispatchTouchEvent(e);
                    e.recycle();
                }
            } catch (NumberFormatException ignored) {}
        });
    }
}
