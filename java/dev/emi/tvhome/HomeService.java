package dev.emi.tvhome;

import android.accessibilityservice.AccessibilityService;
import android.app.AlarmManager;
import android.app.PendingIntent;
import android.content.Intent;
import android.os.SystemClock;
import android.view.accessibility.AccessibilityEvent;
import java.io.File;

/**
 * Unica pieza Java: Android exige una clase para un servicio de accesibilidad.
 * Fire OS no deja sustituir su inicio, asi que cuando aparece se abre TV Home encima.
 * Solo recibe eventos de com.amazon.tv.launcher; no ve teclas ni otras apps.
 */
public final class HomeService extends AccessibilityService {
    /** Los Ajustes de Amazon viven dentro de su inicio: mientras se usan, no se tapa. */
    private boolean settingsOpen;
    /** Titulo de la ventana de Amazon, igual al nombre de su pestana de inicio ("Inicio", "Home"...). */
    private String homeTab = "";

    @Override public void onAccessibilityEvent(AccessibilityEvent e) {
        if (e.getEventType() == AccessibilityEvent.TYPE_VIEW_FOCUSED) {
            // Home o Atras dentro de Ajustes llevan el foco a la pestana de inicio: se sale de Ajustes.
            CharSequence d = e.getContentDescription();
            if (settingsOpen && d != null && d.toString().equals(homeTab)) {
                settingsOpen = false;
                home();
            }
            return;
        }
        CharSequence c = e.getClassName();
        if (c == null || !c.toString().endsWith(".HomeActivity_vNext")) return;
        if (!e.getText().isEmpty()) homeTab = String.valueOf(e.getText().get(0));
        // El launcher deja esta marca justo antes de abrir Ajustes.
        File mark = new File(getFilesDir(), "open_settings");
        boolean fresh = System.currentTimeMillis() - mark.lastModified() < 10000;
        if (mark.delete() && fresh) settingsOpen = true;
        if (!settingsOpen) home();
    }

    /**
     * Tras pulsar Home, Android retiene 5 s los startActivity() de otras apps. Una alarma la
     * lanza el sistema y no espera (requiere alarm_manager_constants min_futurity=0; sin ese
     * ajuste sigue funcionando, pero tarda 5 s).
     */
    private void home() {
        Intent i = new Intent().setClassName(this, "android.app.NativeActivity")
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_NO_ANIMATION);
        PendingIntent p = PendingIntent.getActivity(this, 0, i, PendingIntent.FLAG_UPDATE_CURRENT);
        ((AlarmManager) getSystemService(ALARM_SERVICE))
                .setExact(AlarmManager.ELAPSED_REALTIME_WAKEUP, SystemClock.elapsedRealtime(), p);
    }

    @Override public void onInterrupt() {}
}
