package dev.emi.cast;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.SurfaceView;
import android.view.View;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.widget.ProgressBar;
import android.widget.TextView;
import androidx.media3.common.AudioAttributes;
import androidx.media3.common.C;
import androidx.media3.common.MediaItem;
import androidx.media3.common.PlaybackException;
import androidx.media3.common.Player;
import androidx.media3.common.TrackSelectionOverride;
import androidx.media3.common.Tracks;
import androidx.media3.common.VideoSize;
import androidx.media3.common.text.Cue;
import androidx.media3.common.text.CueGroup;
import androidx.media3.datasource.DefaultHttpDataSource;
import androidx.media3.exoplayer.DefaultLoadControl;
import androidx.media3.exoplayer.ExoPlayer;
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import org.json.JSONException;
import org.json.JSONObject;

/** Reproduce un enlace: directo, o buscandolo primero dentro de una pagina. */
public final class PlayerActivity extends Activity implements Finder.Done, Player.Listener {
    static PlayerActivity current;
    static volatile JSONObject state = new JSONObject();

    private final Handler h = new Handler(Looper.getMainLooper());
    private FrameLayout root;
    private SurfaceView surface;
    private View cover, bar;
    private TextView status, title, time, subs, big;
    private ProgressBar spin, progress;
    private Finder finder;
    private ExoPlayer player;
    private List<Finder.Hit> hits = new ArrayList<>();
    private int hit;
    private long startMs;
    private boolean air, failed;
    private String url = "";
    private long seekTo = -1;

    boolean fromAir() { return air; }

    @Override protected void onCreate(Bundle b) {
        super.onCreate(b);
        current = this;
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        root = new FrameLayout(this);
        root.setBackgroundColor(Color.BLACK);
        surface = new SurfaceView(this);
        cover = new View(this);
        cover.setBackground(new GradientDrawable(GradientDrawable.Orientation.TL_BR, new int[] {0xff10131f, 0xff1c2340}));
        subs = Ui.text(this, 26, Color.WHITE);
        subs.setGravity(Gravity.CENTER);
        subs.setShadowLayer(8, 0, 2, Color.BLACK);
        spin = new ProgressBar(this);
        status = Ui.text(this, 20, 0xddffffff);
        status.setGravity(Gravity.CENTER);
        big = Ui.text(this, 34, Color.WHITE);

        FrameLayout panel = new FrameLayout(this);
        panel.setBackground(new GradientDrawable(GradientDrawable.Orientation.BOTTOM_TOP, new int[] {0xdd000000, 0}));
        title = Ui.text(this, 20, Color.WHITE);
        title.setSingleLine();
        time = Ui.text(this, 15, 0xccffffff);
        progress = new ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal);
        progress.setMax(1000);
        progress.setProgressTintList(android.content.res.ColorStateList.valueOf(Color.WHITE));
        panel.addView(title, Ui.at(-1, -2, Gravity.BOTTOM, 48, 0, 48, 78));
        panel.addView(progress, Ui.at(-1, Ui.dp(6), Gravity.BOTTOM, 48, 0, 48, 58));
        panel.addView(time, Ui.at(-2, -2, Gravity.BOTTOM | Gravity.RIGHT, 0, 0, 48, 28));
        bar = panel;
        bar.setAlpha(0);

        root.addView(surface, Ui.at(-1, -1, Gravity.CENTER, 0, 0, 0, 0));
        root.addView(cover, Ui.at(-1, -1, 0, 0, 0, 0, 0));
        root.addView(subs, Ui.at(-1, -2, Gravity.BOTTOM, 80, 0, 80, 44));
        root.addView(bar, Ui.at(-1, Ui.dp(170), Gravity.BOTTOM, 0, 0, 0, 0));
        root.addView(spin, Ui.at(Ui.dp(54), Ui.dp(54), Gravity.CENTER, 0, 0, 0, 0));
        root.addView(status, Ui.at(-1, -2, Gravity.CENTER, 80, 90, 80, 0));
        root.addView(big, Ui.at(-2, -2, Gravity.CENTER, 0, 0, 0, 0));
        setContentView(root);
        open(getIntent());
    }

    @Override protected void onNewIntent(Intent i) { super.onNewIntent(i); open(i); }

    private void open(Intent i) {
        release();
        url = i.getStringExtra("url");
        startMs = i.getLongExtra("start", 0);
        air = i.getBooleanExtra("air", false);
        failed = false;
        cover.setVisibility(View.VISIBLE);
        subs.setText("");
        spin.setVisibility(View.VISIBLE);
        big.setText("");
        String host = Uri.parse(url).getHost();
        title.setText(air ? "AirPlay" : host == null ? "" : host.replaceFirst("^www\\.", ""));
        publish("buscando");
        if (air) {
            // El iPhone ya da el video exacto (a veces servido por nuestro propio receptor en localhost).
            Finder.Hit one = new Finder.Hit(url, new HashMap<>());
            String p = String.valueOf(Uri.parse(url).getPath());
            one.mime = p.endsWith(".m3u8") ? "application/x-mpegURL" : "";
            hits = new ArrayList<>();
            hits.add(one);
            hit = 0;
            play();
        } else {
            finder = new Finder(this, root, this);
            finder.start(url);
        }
    }

    // --- Finder
    @Override public void status(String s) { status.setText(s); }
    @Override public void found(List<Finder.Hit> list) { finder = null; hits = list; hit = 0; play(); }
    @Override public void failed(String why) { finder = null; fail(why); }

    private void fail(String why) {
        failed = true;
        release();
        cover.setVisibility(View.VISIBLE);
        spin.setVisibility(View.GONE);
        status.setText(why + "\n\nPulsa Atrás para salir");
        publish("error");
        if (air) Air.playback(-1, -1, 0, true);
    }

    private void play() {
        Finder.Hit x = hits.get(hit);
        Log.i(CastService.TAG, "candidato " + (hit + 1) + "/" + hits.size() + " puntos=" + x.score);
        status.setText("Cargando el video…");
        Map<String, String> head = new HashMap<>(x.headers);
        String ua = head.remove("User-Agent");
        DefaultHttpDataSource.Factory http = new DefaultHttpDataSource.Factory().setAllowCrossProtocolRedirects(true).setDefaultRequestProperties(head);
        if (ua != null) http.setUserAgent(ua);
        // Con 900 MB de RAM, el bufer por defecto (125 MB) expulsaria a otras apps.
        DefaultLoadControl load = new DefaultLoadControl.Builder().setTargetBufferBytes(36 << 20).setPrioritizeTimeOverSizeThresholds(false)
                .setBufferDurationsMs(20000, 50000, 1500, 4000).build();
        player = new ExoPlayer.Builder(this).setMediaSourceFactory(new DefaultMediaSourceFactory(http)).setLoadControl(load)
                .setAudioAttributes(new AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build(), true)
                .setSeekBackIncrementMs(10000).setSeekForwardIncrementMs(10000).build();
        player.addListener(this);
        player.setVideoSurfaceView(surface);
        // Subtitulos apagados hasta que se pidan con Menu.
        player.setTrackSelectionParameters(player.getTrackSelectionParameters().buildUpon().setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true).build());
        MediaItem.Builder m = new MediaItem.Builder().setUri(x.url);
        if (x.mime != null && !x.mime.isEmpty()) m.setMimeType(x.mime);
        if (startMs > 0) player.setMediaItem(m.build(), startMs); else player.setMediaItem(m.build());
        player.prepare();
        player.play();
        h.removeCallbacks(tick);
        h.post(tick);
    }

    private final Runnable tick = new Runnable() {
        @Override public void run() {
            if (player == null) return;
            refresh();
            h.postDelayed(this, 500);
        }
    };

    private void refresh() {
        long d = Math.max(0, player.getDuration()), p = seekTo >= 0 ? seekTo : player.getCurrentPosition();
        progress.setProgress(d > 0 ? (int) (p * 1000 / d) : 0);
        progress.setSecondaryProgress(d > 0 ? (int) (player.getBufferedPosition() * 1000 / d) : 0);
        time.setText(player.isCurrentMediaItemLive() ? "En vivo" : clock(p) + " / " + clock(d));
        int st = player.getPlaybackState();
        publish(st == Player.STATE_BUFFERING ? "cargando" : player.getPlayWhenReady() ? "reproduciendo" : "pausado");
        if (air && st != Player.STATE_IDLE) {
            boolean ready = d > 0;
            Air.playback(ready ? d / 1000.0 : 0, ready ? p / 1000.0 : -1, player.isPlaying() ? 1 : 0, st == Player.STATE_ENDED);
        }
    }

    private void publish(String s) {
        try {
            JSONObject o = new JSONObject().put("s", s).put("t", title.getText().toString());
            if (s.equals("error")) o.put("e", status.getText().toString().split("\n")[0]);
            if (player != null) o.put("d", Math.max(0, player.getDuration()) / 1000).put("p", player.getCurrentPosition() / 1000)
                    .put("live", player.isCurrentMediaItemLive()).put("q", player.getVideoSize().height);
            state = o;
        } catch (JSONException ignored) {}
    }

    private static String clock(long ms) {
        long s = ms / 1000;
        return s >= 3600 ? String.format("%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60) : String.format("%d:%02d", s / 60, s % 60);
    }

    // --- Player.Listener
    @Override public void onRenderedFirstFrame() { cover.setVisibility(View.GONE); status.setText(""); }
    @Override public void onPlaybackStateChanged(int st) {
        spin.setVisibility(st == Player.STATE_BUFFERING ? View.VISIBLE : View.GONE);
        if (st == Player.STATE_READY) { status.setText(""); showBar(); }
        if (st == Player.STATE_ENDED) { refresh(); finish(); }
    }
    @Override public void onPlayerError(PlaybackException e) {
        Log.w(CastService.TAG, "reproductor: " + e.getErrorCodeName());
        if (e.errorCode == PlaybackException.ERROR_CODE_BEHIND_LIVE_WINDOW) { player.seekToDefaultPosition(); player.prepare(); return; }
        // A mitad de un video no se cambia a otro candidato: se reintenta el mismo.
        long at = player.getCurrentPosition();
        boolean network = e.errorCode >= 2000 && e.errorCode < 3000;
        if (at > 5000 && network && e.errorCode != PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS && retries++ < 5) {
            h.postDelayed(() -> { if (player != null) player.prepare(); }, 2000);
            return;
        }
        release();
        if (at <= 5000 && ++hit < hits.size()) play();
        else if (e.errorCode >= 6000 && e.errorCode < 7000) fail("El video está protegido con DRM y solo se ve en su propia app");
        else fail("No se pudo reproducir el video (" + e.getErrorCodeName().replace("ERROR_CODE_", "") + ")");
    }
    private int retries;
    @Override public void onVideoSizeChanged(VideoSize v) {
        if (v.width == 0 || v.height == 0) return;
        Ui.fit(surface, root, v.width * v.pixelWidthHeightRatio, v.height);
    }
    @Override public void onCues(CueGroup g) {
        StringBuilder b = new StringBuilder();
        for (Cue c : g.cues) if (c.text != null) b.append(b.length() > 0 ? "\n" : "").append(c.text);
        subs.setText(b);
    }

    // --- control
    void setPlaying(boolean on) { if (player != null) { player.setPlayWhenReady(on); showBar(); } }
    void setVolume(float v) { if (player != null) player.setVolume(v); }
    void seek(long ms) { if (player != null) { player.seekTo(ms); showBar(); } }

    void control(String c, String v) {
        if (c.equals("stop")) { finish(); return; }
        if (player == null) return;
        try {
            switch (c) {
                case "play": setPlaying(true); break;
                case "pause": setPlaying(false); break;
                case "seek": seek(Long.parseLong(v) * 1000); break;
                case "skip": seek(Math.max(0, player.getCurrentPosition() + Long.parseLong(v) * 1000)); break;
                case "subs": nextSubs(); break;
                default:
            }
        } catch (NumberFormatException ignored) {}
    }

    /** Recorre: sin subtitulos, y luego cada pista. */
    private void nextSubs() {
        List<Tracks.Group> text = new ArrayList<>();
        int now = -1;
        for (Tracks.Group g : player.getCurrentTracks().getGroups())
            if (g.getType() == C.TRACK_TYPE_TEXT && g.isSupported()) { if (g.isSelected()) now = text.size(); text.add(g); }
        androidx.media3.common.TrackSelectionParameters.Builder b = player.getTrackSelectionParameters().buildUpon().clearOverridesOfType(C.TRACK_TYPE_TEXT);
        int n = now + 1;
        String label = text.isEmpty() ? "Este video no trae subtítulos" : "Sin subtítulos";
        if (n < text.size()) {
            Tracks.Group g = text.get(n);
            b.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false).setOverrideForType(new TrackSelectionOverride(g.getMediaTrackGroup(), 0));
            String l = g.getTrackFormat(0).label, lang = g.getTrackFormat(0).language;
            label = "Subtítulos: " + (l != null ? l : lang != null ? new java.util.Locale(lang).getDisplayLanguage() : "pista " + (n + 1));
        } else {
            b.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true);
            subs.setText("");
        }
        player.setTrackSelectionParameters(b.build());
        flash(label);
    }

    private void flash(String s) {
        big.setText(s);
        big.setAlpha(1);
        big.animate().alpha(0).setStartDelay(900).setDuration(300).start();
    }

    private void showBar() {
        bar.animate().alpha(1).setDuration(120).start();
        h.removeCallbacks(hideBar);
        h.postDelayed(hideBar, 3500);
    }
    private final Runnable hideBar = () -> { if (player != null && player.getPlayWhenReady()) bar.animate().alpha(0).setDuration(300).start(); };

    /** Mantener pulsada una flecha acelera; el salto se hace al soltar para no recargar en cada paso. */
    private void scrub(int dir, int repeat) {
        if (player.getDuration() <= 0 || player.isCurrentMediaItemLive()) return;
        long from = seekTo >= 0 ? seekTo : player.getCurrentPosition(), step = repeat < 8 ? 10000 : repeat < 25 ? 30000 : 90000;
        seekTo = Math.max(0, Math.min(player.getDuration() - 1000, from + dir * step));
        refresh();
        showBar();
        h.removeCallbacks(commit);
        h.postDelayed(commit, 450);
    }
    private final Runnable commit = () -> { if (player != null && seekTo >= 0) { player.seekTo(seekTo); seekTo = -1; } };

    @Override public boolean onKeyDown(int k, KeyEvent e) {
        if (failed && k == KeyEvent.KEYCODE_DPAD_CENTER) { finish(); return true; }
        if (player == null) return super.onKeyDown(k, e);
        switch (k) {
            case KeyEvent.KEYCODE_DPAD_CENTER: case KeyEvent.KEYCODE_ENTER: case KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE:
                if (e.getRepeatCount() == 0) setPlaying(!player.getPlayWhenReady());
                return true;
            case KeyEvent.KEYCODE_MEDIA_PLAY: setPlaying(true); return true;
            case KeyEvent.KEYCODE_MEDIA_PAUSE: setPlaying(false); return true;
            case KeyEvent.KEYCODE_DPAD_LEFT: case KeyEvent.KEYCODE_MEDIA_REWIND: scrub(-1, e.getRepeatCount()); return true;
            case KeyEvent.KEYCODE_DPAD_RIGHT: case KeyEvent.KEYCODE_MEDIA_FAST_FORWARD: scrub(1, e.getRepeatCount()); return true;
            case KeyEvent.KEYCODE_MENU: if (e.getRepeatCount() == 0) nextSubs(); return true;
            case KeyEvent.KEYCODE_DPAD_UP: case KeyEvent.KEYCODE_DPAD_DOWN: showBar(); return true;
            default: return super.onKeyDown(k, e);
        }
    }

    private void release() {
        h.removeCallbacks(tick);
        h.removeCallbacks(commit);
        seekTo = -1;
        retries = 0;
        if (finder != null) { finder.cancel(); finder = null; }
        if (player != null) { player.release(); player = null; }
    }

    /** Al salir con Home no se sigue reproduciendo a escondidas. */
    @Override protected void onStop() {
        super.onStop();
        finish();
    }

    @Override public void finish() {
        if (air && !isFinishing()) Air.playback(-1, -1, 0, true);
        release();
        super.finish();
    }

    @Override protected void onDestroy() {
        release();
        h.removeCallbacksAndMessages(null);
        if (current == this) { current = null; state = new JSONObject(); }
        super.onDestroy();
    }
}
