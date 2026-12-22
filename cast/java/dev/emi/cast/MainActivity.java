package dev.emi.cast;

import android.app.Activity;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.os.Bundle;
import android.os.Handler;
import android.view.Gravity;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;
import com.google.zxing.BarcodeFormat;
import com.google.zxing.EncodeHintType;
import com.google.zxing.common.BitMatrix;
import com.google.zxing.qrcode.QRCodeWriter;
import java.util.Collections;

/** Explica como enviar y muestra el codigo QR. */
public final class MainActivity extends Activity {
    private final Handler h = new Handler();
    private ImageView qr;
    private TextView link, air;
    private String shown = "";

    @Override protected void onCreate(Bundle b) {
        super.onCreate(b);
        startForegroundService(new Intent(this, CastService.class));
        FrameLayout root = new FrameLayout(this);
        root.setBackground(new GradientDrawable(GradientDrawable.Orientation.TL_BR, new int[] {0xff10131f, 0xff1c2340}));
        LinearLayout left = new LinearLayout(this);
        left.setOrientation(LinearLayout.VERTICAL);
        head(left, "Enviar un enlace", 0);
        body(left, "Escanea el código con el móvil, pega el enlace de un video o de la página donde está, y se abre aquí sin anuncios.");
        link = Ui.text(this, 20, 0xff64b5ff);
        link.setPadding(0, Ui.dp(8), 0, 0);
        left.addView(link);
        head(left, "AirPlay", 34);
        body(left, "En el iPhone, iPad o Mac: Duplicar pantalla, o el botón AirPlay de un video.");
        air = Ui.text(this, 20, 0xff64b5ff);
        air.setPadding(0, Ui.dp(8), 0, 0);
        left.addView(air);
        qr = new ImageView(this);
        root.addView(left, Ui.at(Ui.dp(500), -2, Gravity.CENTER_VERTICAL | Gravity.LEFT, 64, 0, 0, 0));
        root.addView(qr, Ui.at(Ui.dp(260), Ui.dp(260), Gravity.CENTER_VERTICAL | Gravity.RIGHT, 0, 0, 72, 0));
        setContentView(root);
    }

    private void head(LinearLayout l, String s, int top) {
        TextView t = Ui.text(this, 30, Color.WHITE);
        t.setTypeface(android.graphics.Typeface.create("sans-serif-medium", 0));
        t.setPadding(0, Ui.dp(top), 0, Ui.dp(6));
        t.setText(s);
        l.addView(t);
    }

    private void body(LinearLayout l, String s) {
        TextView t = Ui.text(this, 18, 0xccffffff);
        t.setText(s);
        l.addView(t);
    }

    private final Runnable tick = new Runnable() {
        @Override public void run() {
            String a = CastService.address();
            link.setText(a.isEmpty() ? "Sin conexión a la red" : a.substring(7));
            air.setText(CastService.airOk ? "Aparece como «" + CastService.name + "»" : "Iniciando…");
            if (!a.equals(shown)) { shown = a; qr.setImageBitmap(a.isEmpty() ? null : code(a)); }
            h.postDelayed(this, 1000);
        }
    };

    private static Bitmap code(String s) {
        try {
            BitMatrix m = new QRCodeWriter().encode(s, BarcodeFormat.QR_CODE, 520, 520, Collections.singletonMap(EncodeHintType.MARGIN, 2));
            int w = m.getWidth(), hh = m.getHeight();
            int[] px = new int[w * hh];
            for (int i = 0; i < px.length; i++) px[i] = m.get(i % w, i / w) ? 0xff10131f : 0xffffffff;
            return Bitmap.createBitmap(px, w, hh, Bitmap.Config.ARGB_8888);
        } catch (Exception e) {
            return null;
        }
    }

    @Override protected void onResume() { super.onResume(); h.post(tick); }
    @Override protected void onPause() { h.removeCallbacks(tick); super.onPause(); }
}
