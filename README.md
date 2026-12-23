# UnleashedFireTV

Launcher para Fire TV Stick con aspecto de tvOS, limpieza reversible de Fire OS, bloqueo de anuncios y una app para transmitir a la tele. Sin root.

| Parte | Qué hace |
|---|---|
| **TV Home** | Sustituye en la práctica al inicio de Amazon. Rust + OpenGL ES 2, sin Gradle |
| **TV Cast** (`cast/`) | Receptor AirPlay y reproductor de enlaces sin anuncios |
| **Limpieza** (`debloat/`) | Desactiva publicidad, telemetría y apps promocionales de Amazon |
| **Bloqueo de anuncios** (`adblock/`) | DNS privado que filtra anuncios en todas las apps |

Probado en Fire TV Stick de 3ª generación (AFTSS, Fire OS 7, ARMv7). Otros modelos pueden funcionar, pero no están probados. No está afiliado a Amazon ni a Apple; úsalo bajo tu responsabilidad.

## Instalación

Los scripts son para Linux. No hay APK precompilado: se compila en tu computadora.

### 1. Prepara la computadora

- [Rust](https://rustup.rs) con el target de la tele: `rustup target add armv7-linux-androideabi`
- JDK 17, Python 3, git, curl y unzip. Para TV Cast, también cmake, make y perl.
- El SDK de Android en `~/Android/Sdk` (o en `ANDROID_HOME`):

```sh
sdkmanager "platform-tools" "build-tools;34.0.0" "platforms;android-34" "ndk;27.2.12479018"
```

```sh
git clone https://github.com/Emidsm/UnleashedFireTV.git
cd UnleashedFireTV
```

### 2. Prepara el Fire TV

1. En **Configuración → Mi Fire TV → Acerca de**, pulsa 7 veces OK sobre el nombre del dispositivo para activar las opciones para desarrolladores.
2. En **Mi Fire TV → Opciones para desarrolladores**, activa la **depuración ADB**.
3. Mira la IP en **Acerca de → Red**. La tele y la computadora deben estar en la misma red.

La primera vez que se conecte un script, acepta el aviso de depuración en la tele marcando **Permitir siempre**. Si el script falló mientras tanto, repítelo.

### 3. Instala

Cambia `IP` por la de tu tele. Empieza por TV Home; lo demás es opcional.

```sh
./build.sh IP                  # TV Home (pon antes tus fondos, ver abajo)
cast/build.sh IP               # TV Cast; la primera vez descarga y compila dependencias
debloat/debloat.sh apply IP    # limpieza; revisa antes debloat/packages.txt
adblock/adblock.sh on IP       # bloqueo de anuncios
```

La limpieza también desactiva Amazon Music, el navegador Silk y Amazon Kids: si los usas, borra su línea de `debloat/packages.txt`. Es normal que Fire OS rechace algunos paquetes protegidos ("Cannot disable a protected package").

Al terminar, puedes apagar la depuración ADB. Actívala de nuevo para actualizar o deshacer.

## Fondos de pantalla

El repositorio no trae fondos: sin ellos se ve un degradado. Recomendamos poner los tuyos, porque es lo que más cambia el aspecto. Crea la carpeta `wallpapers/`, mete ahí tus imágenes y vuelve a ejecutar `./build.sh IP`.

- **Formato:** `.jpg` (con esa extensión, en minúsculas) de **1920x1080**. Otra proporción se ve estirada y un tamaño mayor solo gasta memoria.
- **Cantidad:** de 5 a 10 está bien. Cambian al volver al inicio y cada 2,5 minutos.
- **Qué elegir:** paisajes, naturaleza, espacio, arquitectura o texturas, con el motivo principal en la mitad superior. Abajo van las apps y arriba a la derecha el reloj; el launcher oscurece esas zonas.
- **Qué evitar:** imágenes con texto o logotipos, muy recargadas o casi blancas.
- **Dónde buscar:** [Unsplash](https://unsplash.com), [Pexels](https://www.pexels.com) o tus propias fotos.

Para recortar una imagen a la medida con ImageMagick:

```sh
mkdir -p wallpapers
magick foto.png -auto-orient -resize 1920x1080^ -gravity center -extent 1920x1080 -strip -quality 88 wallpapers/01.jpg
```

Los fondos van dentro del APK. Si tienes varias teles con gustos distintos, cambia el contenido de `wallpapers/` antes de compilar para cada una. La carpeta queda fuera de git.

## Uso

**TV Home:** muévete con las flechas y abre con OK. Mantén OK sobre una app para moverla, ocultarla, ver su información o desinstalarla. Si tras instalar sigue a la vista el inicio de Amazon, abre cualquier app y pulsa Home.

**TV Cast:**

- **AirPlay**: en el iPhone, iPad o Mac elige la tele en Duplicar pantalla, o usa el botón AirPlay de un video o de la música. 1080p60; en un Fire TV 4K anuncia 4K por HEVC (sin probar).
- **Enlaces**: abre `http://IP:8099` en el móvil (la app muestra el QR) y pega un enlace directo (HLS, DASH, MP4) o el de una página. La página se abre oculta en la tele, con los anuncios bloqueados, y solo se reproduce el video. No sirve con DRM; los de YouTube se abren en su app.
- En el mando: OK pausa, las flechas saltan y Menú cambia los subtítulos.

Cualquiera en la misma red Wi-Fi puede enviar a la tele, igual que con un Chromecast.

**Bloqueo de anuncios:** `adblock/adblock.sh on|off|status IP [servidor]`. Usa AdGuard por defecto, y todas las consultas DNS de la tele pasan por ese servidor. No quita los anuncios que van dentro del propio video (YouTube, Prime Video, Tubi).

## Deshacer

```sh
./setup.sh IP --undo             # quita TV Home y vuelve al inicio de Amazon
debloat/debloat.sh restore IP    # reactiva los paquetes y los ajustes originales
adblock/adblock.sh off IP        # quita el DNS privado
```

TV Cast se desinstala como cualquier app.

**Si configuras varias teles:** `debloat.sh` guarda los ajustes originales en `debloat/backup/` solo la primera vez. Antes de pasar a otra tele, renombra esa carpeta (por ejemplo, a `debloat/backup-sala`) y devuélvele su nombre para restaurar. Esos respaldos son personales: no los publiques.

## Desarrollo

- `src/lib.rs` interfaz y navegación · `src/gfx.rs` dibujo · `src/android.rs` JNI · `HomeService.java` botón Home (ver sus comentarios).
- `./build.sh` sin IP solo compila. `FAST=1 cast/build.sh IP` compila más rápido, con un APK más grande.
- La firma se crea en `~/.android/tvhome.keystore`. Guárdala: sin ella hay que desinstalar antes de actualizar.

## Licencias

`cast/` usa [UxPlay](https://github.com/FDH2/UxPlay) y se distribuye con licencia GPL-3.0 (`cast/LICENSE`). La tipografía Inter usa la SIL Open Font License (`assets/LICENSE.txt`).
