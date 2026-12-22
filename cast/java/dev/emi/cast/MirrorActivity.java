package dev.emi.cast;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.os.Bundle;
import android.view.Gravity;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import android.view.WindowManager;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.TextView;

/** Pantalla duplicada del iPhone, o la cancion en curso si solo llega sonido. */
public final class MirrorActivity extends Activity implements SurfaceHolder.Callback {
    static MirrorActivity current;
    private FrameLayout root;
    private SurfaceView surface;
    private View music;
    private ImageView art;
    private TextView song;
    private boolean ended;

    @Override protected void onCreate(Bundle b) {
        super.onCreate(b);
        current = this;
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        root = new FrameLayout(this);
        root.setBackgroundColor(Color.BLACK);
        surface = new SurfaceView(this);
        surface.getHolder().addCallback(this);
        FrameLayout m = new FrameLayout(this);
        m.setBackground(new GradientDrawable(GradientDrawable.Orientation.TL_BR, new int[] {0xff10131f, 0xff1c2340}));
        art = new ImageView(this);
        song = Ui.text(this, 26, Color.WHITE);
        song.setGravity(Gravity.CENTER);
        m.addView(art, Ui.at(Ui.dp(280), Ui.dp(280), Gravity.CENTER, 0, 0, 0, 60));
        m.addView(song, Ui.at(-1, -2, Gravity.CENTER, 80, 330, 80, 0));
        music = m;
        root.addView(surface, Ui.at(-1, -1, Gravity.CENTER, 0, 0, 0, 0));
        root.addView(music, Ui.at(-1, -1, 0, 0, 0, 0, 0));
        setContentView(root);
        mode(getIntent());
    }

    @Override protected void onNewIntent(Intent i) { super.onNewIntent(i); ended = false; mode(i); }

    private void mode(Intent i) {
        music.setVisibility(i.getBooleanExtra("audio", false) ? View.VISIBLE : View.GONE);
        track();
    }

    private void track() {
        art.setImageBitmap(CastService.cover);
        song.setText(CastService.track.trim().isEmpty() ? "Audio por AirPlay" : CastService.track.trim());
    }

    void onAir(int what, double a, double b) {
        if (what == Air.MIRROR_SIZE) Ui.fit(surface, root, (float) a, (float) b);
        else if (what == Air.META) track();
        else if (what == Air.MIRROR_STOP || what == Air.AUDIO_STOP) { ended = true; finish(); }
        else if (what == Air.MIRROR_START) { ended = false; music.setVisibility(View.GONE); }
    }

    @Override public void surfaceCreated(SurfaceHolder s) { Air.surface(s.getSurface()); }
    @Override public void surfaceChanged(SurfaceHolder s, int f, int w, int h) {}
    @Override public void surfaceDestroyed(SurfaceHolder s) { Air.surface(null); }

    /** Atras o Home cortan la transmision; si no, el iPhone seguiria mandando a ciegas. */
    @Override protected void onStop() {
        super.onStop();
        if (!ended && music.getVisibility() != View.VISIBLE) Air.kick();
        ended = true;
        finish();
    }

    @Override public void onBackPressed() {
        if (!ended) Air.kick();
        ended = true;
        finish();
    }

    @Override protected void onDestroy() {
        if (current == this) current = null;
        super.onDestroy();
    }
}
