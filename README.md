# UnleashedFireTV

TV Home: launcher para Fire TV Stick (Fire OS 7, ARMv7) con aspecto de tvOS. Rust + OpenGL ES 2, sin Gradle.

- `./build.sh IP` compila, instala y activa. `./setup.sh IP --undo` lo quita y vuelve al inicio de Amazon.
- `debloat/debloat.sh apply|restore IP` desactiva o reactiva los paquetes de `debloat/packages.txt`.
- `wallpapers/*.jpg` (1920x1080, fuera de git) son los fondos: cambian al volver al inicio y cada 2,5 minutos. Sin ellos queda un degradado.

Requiere Rust con el target `armv7-linux-androideabi`, JDK 17, y en `~/Android/Sdk`: build-tools 34.0.0, platform android-34 y NDK 27.2.12479018.
La firma está en `~/.android/tvhome.keystore`: sin ella hay que desinstalar antes de actualizar.

`src/lib.rs` interfaz y navegación · `src/gfx.rs` dibujo · `src/android.rs` JNI · `HomeService.java` botón Home (ver sus comentarios).
