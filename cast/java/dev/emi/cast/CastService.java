package dev.emi.cast;

import android.app.AlarmManager;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.media.MediaCodecInfo;
import android.media.MediaCodecList;
import android.net.ConnectivityManager;
import android.net.LinkAddress;
import android.net.LinkProperties;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.NetworkRequest;
import android.net.Uri;
import android.net.wifi.WifiManager;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.SystemClock;
import android.provider.Settings;
import android.util.Base64;
import android.util.Log;
import android.view.Display;
import android.view.WindowManager;
import java.io.File;
import java.net.Inet4Address;
import java.security.SecureRandom;

/** Siempre encendido: anuncia la tele por AirPlay y atiende la web que se abre desde el movil. */
public final class CastService extends Service implements Air.Listener {
    static final String TAG = "cast";
    static volatile String ip = "";
    static volatile String name = "";
    static volatile boolean airOk;
    static String track = "";
    static Bitmap cover;

    private final Handler main = new Handler(Looper.getMainLooper());
    private WifiManager.MulticastLock multicast;
    private ConnectivityManager.NetworkCallback net;
    private Web web;

    static String address() { return ip.isEmpty() ? "" : "http://" + ip + ":" + Web.PORT; }

    @Override public void onCreate() {
        super.onCreate();
        NotificationManager nm = getSystemService(NotificationManager.class);
        nm.createNotificationChannel(new NotificationChannel("cast", "TV Cast", NotificationManager.IMPORTANCE_MIN));
        startForeground(1, new Notification.Builder(this, "cast").setSmallIcon(R.drawable.mark).setContentTitle("TV Cast").build());

        String n = Settings.Global.getString(getContentResolver(), "device_name");
        name = n == null || n.trim().isEmpty() ? "Fire TV" : n.trim();
        multicast = ((WifiManager) getApplicationContext().getSystemService(WIFI_SERVICE)).createMulticastLock("cast");
        multicast.acquire();
        Air.listener = this;
        web = new Web(this);
        web.start();

        ConnectivityManager cm = getSystemService(ConnectivityManager.class);
        net = new ConnectivityManager.NetworkCallback() {
            @Override public void onLinkPropertiesChanged(Network network, LinkProperties lp) {
                for (LinkAddress a : lp.getLinkAddresses())
                    if (a.getAddress() instanceof Inet4Address) {
                        String now = a.getAddress().getHostAddress();
                        main.post(() -> { if (!now.equals(ip)) { ip = now; restartAir(); } });
                        return;
                    }
            }
        };
        cm.registerNetworkCallback(new NetworkRequest.Builder().addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
                .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET).build(), net);
    }

    /** Se rehace al cambiar de red: el anuncio mDNS lleva la direccion dentro. */
    private void restartAir() {
        Display d = getSystemService(WindowManager.class).getDefaultDisplay();
        int w = 1920, h = 1080;
        for (Display.Mode m : d.getSupportedModes())
            if (m.getPhysicalWidth() > w) { w = m.getPhysicalWidth(); h = m.getPhysicalHeight(); }
        // 4K solo si la tele y el decodificador HEVC llegan de verdad; el Fire TV Stick de 3a gen. se queda en 1080p.
        boolean uhd = w >= 3840 && hevc(3840, 2160);
        if (!uhd) { w = 1920; h = 1080; }
        int port = Air.start(name, mac(), new File(getFilesDir(), "airplay.pem").getPath(), w, h, 60, uhd);
        airOk = port > 0;
        Log.i(TAG, "AirPlay " + port + " " + w + "x" + h + " en " + ip);
    }

    private static boolean hevc(int w, int h) {
        for (MediaCodecInfo i : new MediaCodecList(MediaCodecList.REGULAR_CODECS).getCodecInfos()) {
            if (i.isEncoder()) continue;
            for (String t : i.getSupportedTypes())
                if (t.equalsIgnoreCase("video/hevc") && i.getCapabilitiesForType(t).getVideoCapabilities().isSizeSupported(w, h)) return true;
        }
        return false;
    }

    /** Identificador estable y propio: no se usa la MAC real. */
    private byte[] mac() {
        SharedPreferences p = getSharedPreferences("cast", MODE_PRIVATE);
        String s = p.getString("id", null);
        if (s != null) return Base64.decode(s, 0);
        byte[] b = new byte[6];
        new SecureRandom().nextBytes(b);
        b[0] = (byte) ((b[0] | 2) & 0xfe);
        p.edit().putString("id", Base64.encodeToString(b, Base64.NO_WRAP)).apply();
        return b;
    }

    @Override public void onAir(int what, double a, double b, String s) {
        PlayerActivity p = PlayerActivity.current;
        switch (what) {
            case Air.MIRROR_START:
                show(this, new Intent(this, MirrorActivity.class));
                break;
            case Air.AUDIO_START:
                track = "";
                cover = null;
                show(this, new Intent(this, MirrorActivity.class).putExtra("audio", true));
                break;
            case Air.URL_PLAY:
                play(this, s, (long) (a * 1000), true);
                break;
            case Air.META:
                track = s;
                break;
            case Air.URL_SEEK: if (p != null) p.seek((long) (a * 1000)); break;
            case Air.URL_RATE: if (p != null) p.setPlaying(a > 0); break;
            case Air.URL_STOP: if (p != null && p.fromAir()) p.finish(); break;
            case Air.VOLUME: if (p != null && p.fromAir()) p.setVolume((float) a); break;
            default:
        }
        if (MirrorActivity.current != null) MirrorActivity.current.onAir(what, a, b);
    }

    @Override public void onCover(byte[] jpeg) {
        BitmapFactory.Options o = new BitmapFactory.Options();
        o.inJustDecodeBounds = true;
        BitmapFactory.decodeByteArray(jpeg, 0, jpeg.length, o);
        for (o.inSampleSize = 1; o.outWidth / o.inSampleSize > 1000; o.inSampleSize *= 2);
        o.inJustDecodeBounds = false;
        cover = BitmapFactory.decodeByteArray(jpeg, 0, jpeg.length, o);
        if (MirrorActivity.current != null) MirrorActivity.current.onAir(Air.META, 0, 0);
    }

    static void play(Context c, String url, long startMs, boolean air) {
        String yt = youtube(url);
        if (yt != null) {
            // YouTube no entrega un enlace de video reproducible: lo abre su propia app.
            Intent i = new Intent(Intent.ACTION_VIEW, Uri.parse("https://www.youtube.com/watch?v=" + yt)).setPackage("com.amazon.firetv.youtube");
            if (i.resolveActivity(c.getPackageManager()) != null) { show(c, i); return; }
        }
        show(c, new Intent(c, PlayerActivity.class).putExtra("url", url).putExtra("start", startMs).putExtra("air", air));
    }

    static String youtube(String url) {
        Uri u = Uri.parse(url);
        String h = u.getHost() == null ? "" : u.getHost().toLowerCase();
        String id = null;
        if (h.equals("youtu.be")) id = u.getLastPathSegment();
        else if (h.equals("youtube.com") || h.endsWith(".youtube.com")) {
            id = u.getQueryParameter("v");
            if (id == null && u.getPathSegments().size() == 2 && u.getPath().matches("/(shorts|live|embed)/.*")) id = u.getLastPathSegment();
        }
        return id != null && id.matches("[\\w-]{11}") ? id : null;
    }

    /** Por alarma y no directo: tras pulsar Home, Android retiene 5 s los startActivity() de segundo plano. */
    static void show(Context c, Intent i) {
        i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_NO_ANIMATION);
        PendingIntent p = PendingIntent.getActivity(c, 0, i, PendingIntent.FLAG_UPDATE_CURRENT);
        ((AlarmManager) c.getSystemService(ALARM_SERVICE)).setExact(AlarmManager.ELAPSED_REALTIME_WAKEUP, SystemClock.elapsedRealtime(), p);
    }

    @Override public int onStartCommand(Intent i, int flags, int id) { return START_STICKY; }
    @Override public IBinder onBind(Intent i) { return null; }

    @Override public void onDestroy() {
        getSystemService(ConnectivityManager.class).unregisterNetworkCallback(net);
        web.close();
        Air.listener = null;
        Air.stop();
        ip = "";
        multicast.release();
        super.onDestroy();
    }
}
