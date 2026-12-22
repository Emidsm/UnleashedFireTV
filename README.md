# UnleashedFireTV

TV Home: launcher para Fire TV Stick (Fire OS 7, ARMv7) con aspecto de tvOS. Rust + OpenGL ES 2, sin Gradle.

- `./build.sh IP` compila, instala y activa. `./setup.sh IP --undo` lo quita y vuelve al inicio de Amazon.
- `debloat/debloat.sh apply|restore IP` desactiva o reactiva los paquetes de `debloat/packages.txt`.
- `wallpapers/*.jpg` (1920x1080, fuera de git) son los fondos: cambian al volver al inicio y cada 2,5 minutos. Sin ellos queda un degradado.

## TV Cast (`cast/`)

App aparte que sustituye a AirScreen y Web Video Caster:

- **AirPlay**: duplicar pantalla de iPhone, iPad o Mac, música, y el botón AirPlay de un video. 1080p60; en un Fire TV 4K anuncia 4K por HEVC (sin probar: el Stick de 3ª gen. solo saca 1080p).
- **Enlaces**: abre `http://IP-de-la-tele:8099` en el móvil (la app muestra el QR) y pega un enlace directo (HLS, DASH, MP4) o el de una página. La página se abre oculta en la tele, con los anuncios bloqueados, y solo se reproduce el video. No sirve con DRM; los de YouTube se abren en su app.
- En el mando: OK pausa, flechas saltan, Menú cambia subtítulos.

`cast/build.sh IP` compila e instala (`FAST=1` para desarrollo). La primera vez `cast/deps.sh` descarga y compila las dependencias; necesita además cmake.
Usa UxPlay, así que `cast/` se distribuye con licencia GPL-3.0 (`cast/LICENSE`).
Cualquiera en la misma red Wi-Fi puede enviar a la tele, igual que con un Chromecast.

## Bloqueo de anuncios

`adblock/adblock.sh on|off|status IP [servidor]` activa el DNS privado de Android con un servidor que filtra anuncios (AdGuard por defecto) para todas las apps.
Las consultas DNS de la tele pasan por ese servidor. No quita los anuncios que van dentro del propio video (YouTube, Prime Video, Tubi).

## Compilar TV Home

Requiere Rust con el target `armv7-linux-androideabi`, JDK 17, y en `~/Android/Sdk`: build-tools 34.0.0, platform android-34 y NDK 27.2.12479018.
La firma está en `~/.android/tvhome.keystore`: sin ella hay que desinstalar antes de actualizar.

`src/lib.rs` interfaz y navegación · `src/gfx.rs` dibujo · `src/android.rs` JNI · `HomeService.java` botón Home (ver sus comentarios).
