package dev.emi.cast;

import android.content.Context;
import android.content.res.Resources;
import android.view.Gravity;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.TextView;

final class Ui {
    static int dp(float v) { return Math.round(v * Resources.getSystem().getDisplayMetrics().density); }

    static TextView text(Context c, float sp, int color) {
        TextView t = new TextView(c);
        t.setTextSize(sp);
        t.setTextColor(color);
        return t;
    }

    /** Margenes en dp. */
    static FrameLayout.LayoutParams at(int w, int h, int gravity, int l, int t, int r, int b) {
        FrameLayout.LayoutParams p = new FrameLayout.LayoutParams(w, h, gravity);
        p.setMargins(dp(l), dp(t), dp(r), dp(b));
        return p;
    }

    /** Ajusta la vista a la proporcion del video, centrada y sin deformar. */
    static void fit(View v, View box, float w, float h) {
        float k = Math.min(box.getWidth() / w, box.getHeight() / h);
        if (k <= 0) return;
        v.setLayoutParams(new FrameLayout.LayoutParams(Math.round(w * k), Math.round(h * k), Gravity.CENTER));
    }

    private Ui() {}
}
