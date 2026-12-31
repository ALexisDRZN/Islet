# Proyecto-Islet

Isla flotante para Windows en Rust. El diseño y las reglas están en `DISENO.md`; leerlo antes de cambiar algo.

- Compilar: `.\construir.ps1` (deja `Islet.exe`). Otros comandos: `.\construir.ps1 test --workspace`, `.\construir.ps1 clippy --workspace`.
- Los paquetes de Rust viven en `D:\Proyectos\Dependencias\cargo` (`CARGO_HOME`); el script ya lo define.
- `crates/core` es el contrato entre los demás crates: si cambia, revisar todos.
- Revisar cambios de interfaz con `islet --shot <vista> salida.png` y mirar la imagen (`--shot todas <carpeta>` las dibuja todas).
- Probar en vivo con `--exit-after`, `--probe` e `ISLET_PRUEBA` (tabla en `DISENO.md`), siempre con `ISLET_DATA` en una carpeta temporal.
- Nunca encender FPS ni pedir el permiso de notificaciones en una prueba: abren avisos de Windows al usuario.
- Las pruebas de grabación de `capture` van aparte: `ISLET_FFMPEG=D:/Proyectos/Dependencias/ffmpeg/actual/bin` y `cargo test -p islet-capture -- --ignored --test-threads=1`.
- Publicar una versión: `cargo build --release --locked -p islet` **sin** `construir.ps1` (el script mete la ruta de ffmpeg de esta PC), copiar el exe a `publicar\Islet.exe` y subirlo con `gh release create vX.Y.Z publicar\Islet.exe LICENCIAS-DE-TERCEROS.txt` (`Dependencias\gh\bin\gh.exe`). Si cambian las librerías, rehacer `LICENCIAS-DE-TERCEROS.txt`.
- `.cargo/config.toml` mete el motor de C++ en el exe: sin eso no abre en PCs que no lo tengan.
