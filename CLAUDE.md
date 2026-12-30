# Proyecto-Islet

Isla flotante para Windows en Rust. El diseño y las reglas están en `DISENO.md`; leerlo antes de cambiar algo.

- Compilar: `.\construir.ps1` (deja `Islet.exe`). Otros comandos: `.\construir.ps1 test --workspace`, `.\construir.ps1 clippy --workspace`.
- Los paquetes de Rust viven en `D:\Proyectos\Dependencias\cargo` (`CARGO_HOME`); el script ya lo define.
- `crates/core` es el contrato entre los demás crates: si cambia, revisar todos.
- Revisar cambios de interfaz con `islet --shot <vista> salida.png` y mirar la imagen (`--shot todas <carpeta>` las dibuja todas).
- Probar en vivo con `--exit-after`, `--probe` e `ISLET_PRUEBA` (tabla en `DISENO.md`), siempre con `ISLET_DATA` en una carpeta temporal.
- Nunca encender FPS ni pedir el permiso de notificaciones en una prueba: abren avisos de Windows al usuario.
- Las pruebas de grabación de `capture` van aparte: `ISLET_FFMPEG=D:/Proyectos/Dependencias/ffmpeg/actual/bin` y `cargo test -p islet-capture -- --ignored --test-threads=1`.
