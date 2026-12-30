# Islet: diseño

Isla flotante para Windows 10/11, en Rust nativo (Direct2D + DirectWrite + DirectComposition, sin navegador ni frameworks). Nombre, textos, iconos y aspecto son propios: no copiar los de NotchPixel ni los de Apple. Interfaz en español; el nombre del producto es "Islet".

## Crates
| Crate | Responsabilidad |
|---|---|
| `core` | Contrato: `State`, `Event`, `Action`, `Config`, `Spring`. |
| `gfx` | Dispositivos D3D11/D2D/DWrite/DComp y `Canvas`. |
| `media` | Canción actual (GSMTC) y audio (WASAPI). `Media::start(Sink)`, `handle(&Action) -> bool`. |
| `system` | CPU/GPU/RAM/red, batería, portapapeles, estante, temporizadores, agentes. `System::start(Sink, &Config)`, `handle(&Action) -> bool`. |
| `convert` | Convertidor de archivos: cola propia, imágenes con WIC, PDF, Office y ffmpeg. |
| `weather` | Clima de Open-Meteo por ciudad escrita por el usuario. |
| `web` | Navegador flotante con WebView2 (cargador estático: no hace falta ninguna DLL junto al exe). |
| `live` | Notificaciones de Windows, FPS con ayudante elevado y temperatura de la GPU. |
| `capture` | Selector, editor, OCR, códigos, cuentagotas y video. Ventanas y hilo propios; `CaptureEvent` cuenta cómo va. |
| `online` | Letra, radio y reproductor propio, clima ampliado, traducción, datos de los chats, favoritos y voz. Todo lo de red pasa por `net` y expone su `PRIVACY`. |
| `look` | Temas propios, escenas, vidrio, selector de color y personaje. |
| `widgets` | Tarjetas del escritorio, en su propio hilo. |
| `app` | Ventana, entrada, bandeja, vistas, unión de todo. Binario `islet`. |

`handle` devuelve true si la acción era suya; nunca bloquea al hilo de la interfaz (encola a su hilo). `Drop` detiene los hilos y restaura todo.

## API de `gfx`
```rust
pub struct Gfx;                     // dispositivos; Gfx::new() -> windows::core::Result<Self>. Se recrea si se pierde el dispositivo.
impl Gfx {
  pub fn window_target(&self, hwnd: HWND, w: u32, h: u32) -> Result<WindowTarget>; // swapchain de composición, alfa premultiplicado
  pub fn render_to_png(&self, w: u32, h: u32, scale: f32, path: &Path, f: impl FnOnce(&Canvas)) -> Result<()>; // para pruebas visuales
}
impl WindowTarget { pub fn resize(&mut self, w, h) -> Result<()>; pub fn draw(&mut self, scale: f32, f: impl FnOnce(&Canvas)) -> Result<()>; }
#[derive(Clone, Copy)] pub struct Rect { x, y, w, h: f32 }   // píxeles lógicos; con inset, contains, center, split helpers
#[derive(Clone, Copy)] pub struct Color { r, g, b, a: f32 }  // Color::hex(0xRRGGBB), .alpha(f), .mix(other, t)
pub enum Weight { Regular, Medium, Semibold, Bold }  pub enum Align { Start, Center, End }
pub struct Text { size, weight, color, align, lines: u32 /*máx., con puntos suspensivos*/, tabular: bool }
impl Canvas {
  fill_round(rect, radius, color); stroke_round(rect, radius, width, color); fill_gradient(rect, radius, from, to, angle);
  island(rect, r_top, r_bottom, ears: f32, color);  // silueta principal: esquinas de curvatura continua; `ears` = curvas cóncavas al pegarse al borde
  circle(center, r, color); arc(center, r, from_deg, sweep_deg, width, color); line(..); polyline(points, width, color); area(points, base_y, from, to);
  shadow(rect, radius, blur, color);
  text(&str, rect, &Text) ; measure(&str, max_w, &Text) -> (f32, f32);
  image(&Pixels, rect, radius);  // con caché de bitmaps por Arc
  icon(Icon, rect, color);       // iconos vectoriales propios, trazo redondeado de 1.6 sobre lienzo 24x24
  clip_round(rect, radius, |c| ..); layer(opacity, |c| ..); transform(scale, origin, dx, dy, |c| ..); blur opcional
}
```
Fuente: Segoe UI Variable (Text/Display) y, si no existe, Segoe UI. Números que cambian: tabulares.

## Ventana
- `WS_POPUP` + `WS_EX_NOREDIRECTIONBITMAP | TOPMOST | TOOLWINDOW | NOACTIVATE`; Per-Monitor V2. Por defecto, centrada arriba del monitor principal, a `top_margin`.
- **Fuera de la silueta los clics deben llegar a lo que haya debajo**, siempre. Nada de una ventana grande invisible que robe clics.
- Solo toma el foco cuando el usuario escribe en un campo; al cerrar lo devuelve.
- **Sitio:** la compacta se arrastra a donde sea (`place.rs`, geometría pura). `Config::places` guarda, por monitor, la fracción del recorrido posible: aguanta otra resolución o escala y nunca queda fuera del área útil. Imán en el centro de arriba, que es "sin sitio guardado". Abierta crece hacia donde hay lugar (`Frame::up`: la barra de iconos va siempre junto al borde que no se mueve) y se corre lo necesario para caber. La ventana solo mide el lienzo y se mueve con la isla.
- **Tira:** lanzada hacia arriba (o con su atajo, botón o menú) se esconde y deja una raya; un clic o jalarla hacia abajo la devuelve a donde estaba.
- **Ceder el paso** (`front.rs`): si el puntero llega a la compacta a más de 1200 px/s y hay un programa debajo, se atenúa y no recibe nada hasta que salga o se detenga 0.35 s. La velocidad sale del historial de Windows (`GetMouseMovePointsEx`), sin vigilar el ratón; solo se mira cada 30 ms mientras está encima.
- **Seguir al ratón:** una mirada por segundo, y solo si está encendido y hay más de un monitor.
- **Ocultarse:** con apps a pantalla completa si `hide_in_fullscreen`, y ante los programas de `hide_apps` (nombre, ruta o carpeta). Se revisa cuando Windows avisa que cambió la ventana del frente, nunca por tiempo.
- `hide_in_capture` usa `WDA_EXCLUDEFROMCAPTURE` (Windows 10 2004 o posterior; antes, Windows lo rechaza y Ajustes lo dice).
- Reacciona a cambio de DPI, resolución, monitor y suspensión.
- **En reposo no dibuja**: 0 % de CPU. Anima a la frecuencia del monitor solo mientras algo se mueve. Compacta con música: máximo 15 cuadros/s.
- Una sola instancia (mutex); abrir otra vez muestra la que ya corre.
- Bandeja: Abrir, Esconder/Sacar, Volver al centro, Fijar en su sitio, Iniciar con Windows (apagado por defecto, solo HKCU Run al activarlo), Carpeta de datos, Salir.
- Atajos globales (`Config::shortcuts`): vienen puestos Ctrl+Alt+Espacio (abrir/cerrar) y Ctrl+Alt+J (barra de comandos; si esa combinación ya es de otro atajo del usuario, no se pone, y quitarlo se recuerda como `none`). Se graban en Ajustes; se rechazan los de Windows, los de copiar y pegar, los repetidos y los que en ese teclado escriben un carácter con AltGr. Si uno está ocupado, se sigue sin él y Ajustes lo dice. Esc cierra.

## Control, vigilancia y agenda (`app/src/hub`)
- `hub/logic.rs` es la parte de `App` y `hub/main.rs` la de `Main`; el resto de los archivos compartidos solo los llaman. Llegan `HubNews`, salen `HubOut` y la interfaz manda `HubCmd`.
- `hub/services.rs`: mezclador, brillo, radios, VPN y buscador de programas viven mientras su vista está abierta y unos segundos más. `Quiet`, `Desktop` y `Plan` siempre: los dos primeros deshacen al arrancar lo que dejara un cierre brusco, y se sueltan al salir o al cerrar la sesión, después de `hub_finish`, que recoge lo que se estuviera escribiendo. `airplane.json` dice qué radios faltan por encender: cada una se apunta antes de apagarla y sale solo cuando consta que volvió.
- **Órdenes de la barra de comandos:** todas salen de `hub::commands::orders(&State)`. Una más es una línea: `Order::new(id, nombre, icono, palabras, Action o Cmd)`. Las que cortan el trabajo van en `Cmd::Ask`.
- **Cronómetro:** en marcha muestra segundos enteros y se dibuja una vez por segundo; las décimas salen en pausa y en las vueltas.
- Lo que Windows tarda en cumplir se marca en `Hub::pending` hasta que contesta o pasan 8 s. No molestar puesto por el usuario no se toca, ni siquiera por el Pomodoro.

## Aspecto
- Isla casi negra, borde interior de 1 px muy tenue, sombra suave. Compacta ~ 190x36, abierta ~ 560 de ancho y alto según la vista (máx. 420, `MAX_H`; las listas se quedan en `views::LIST_BODY` y lo que se lee llega a `views::MAX_BODY`). Al abrir, el resorte rebota apenas (ratio 0.8, 0.38 s); al cerrar, sin rebote (0.30 s). El contenido entra con opacidad y 6 px de desplazamiento, un poco después de la forma.
- Escala 4/8 px, texto mínimo 11, objetivos de clic mínimo 28. Un solo acento por tema; el de la portada manda en Música. Contraste AA.
- Temas: Ink (negro/menta), Aurora (azul noche con degradado animado muy lento), Ember (carbón/naranja), Moss (verde oscuro), Paper (claro).
- **Temas propios** (`app/style.rs`): `Style::wear` dice cuál se lleva. `Classic` es `Shell::look = None`: el camino de siempre, sin nada nuevo que calcular. Los del usuario van en `temas.json`, aparte de `config.json`, y se leen uno a uno. `App::palette()` es la única fuente de color; `for_web` y `for_widgets` la traducen.
- Escena y vidrio no conviven: elegir uno quita el otro. Las escenas corren a 15 c/s solo con la isla abierta; con las animaciones apagadas, ahorro de energía o 20 % de batería o menos, se quedan quietas, igual que el personaje.
- **Personaje** (`app/buddy.rs`): su ánimo sale de `State`, sin preguntar nada a Windows, y su reacción a cada aviso, de `buddy::reaction`. Entre parpadeos no pide cuadros, y dormido tampoco.
- Respetar "Mostrar animaciones en Windows" (SPI_GETCLIENTAREAANIMATION): si está apagado, transiciones instantáneas.
- Estados vacíos con una frase útil, no un hueco.

## Unión (`app`)
- `App` es comportamiento puro: recibe `News` y deja órdenes en `out`; `Main` (`window.rs`) las cumple. Las llamadas de los servicios solo encolan un `News` y despiertan la ventana.
- `State` de `app` envuelve al de `core` (`base`) y le suma conversiones, clima, notificaciones y FPS. `core` sigue sin tipos de Windows.
- `services.rs` enciende cada servicio la primera vez que hace falta y lo apaga en otro hilo: soltar Office o WebView2 puede tardar segundos.
- **Captura, música propia, letra, clima ampliado, traducción, chats y voz** van en archivos `*_b.rs`, hijos de los de siempre: `app_b` (comportamiento, órdenes `Do`), `services_b` (`Order` → servicio, uno por función encendida), `state_b` (`State::extra`), `activity_b` (compacta) y `views/{capture,music_b,weather_b,translate,chats,consent}`. Sus ajustes son `Config::tools`.
- **Encender algo que sale de la PC** pasa siempre por `views::consent`, que enseña el `PRIVACY` de su módulo: un interruptor nunca lo enciende directo.
- **Voz:** el micrófono sigue a la pulsación. Soltar, perder el ratón, bloquear la sesión o esconder la isla lo cierran; con el atajo se mira la tecla cada 30 ms solo mientras está pulsada. `voice_b::programs` es el único sitio que decide qué programas se pueden abrir: los favoritos y el índice de la barra de comandos (`Extra::programs`, vivo solo con la voz encendida), sin guiones ni consolas con argumentos. Ninguna orden destruye nada, porque ninguna pide confirmación.
- **Grabación:** `Progress` dice qué sonido está abierto de verdad y con eso se rotula; apagarlo suelta el dispositivo y su pista sigue en silencio. Un salto de más de 2 s entre cuadros es la PC dormida y se descuenta; al aviso de suspensión (`PBT_APMSUSPEND`) el video se cierra antes. Grabando, la isla nunca pasa a `Mode::Hidden`, y su afinidad de captura la manda el grabador hasta que termina.
- **Al salir:** se ocultan las ventanas, se sueltan los servicios y se esperan hasta 15 s atendiendo mensajes, para no dejar huérfanos a ffmpeg, Office, WebView2 ni al ayudante. Al final `window::end` termina el proceso sin volver de `main`: tras convertir un PDF a imagen, la descarga de DLL de Windows cambiaba el código de salida a 0x87A.
- `panic = "unwind"`: un archivo dañado no puede cerrar la isla. Las funciones `extern "system"` abortan en vez de cruzar la frontera.
- **Modos de ventana:** isla, contador (solo la ventana de dibujo, chica, sin clics, cuando hay pantalla completa y un juego medido) u oculta.
- `Config` se lee campo por campo: un archivo viejo o dañado conserva lo que se entienda; ante la duda, sin red.

## Vista compacta (una "actividad en vivo", por prioridad)
0. Alarma que suena: gana a todo, aun en pantalla completa, hasta pararla.
1. Aviso temporal (4 s): recordatorio que venció (se queda hasta atenderlo), agente que te necesita, cargador conectado/desconectado, batería baja, "Copiado", conversión terminada, notificación nueva (solo el nombre del programa, salvo "Mostrar contenido").
2. Grabación en marcha (tiempo, tamaño, Pausar, Detener). 3. Agente esperando permiso. 4. Conversión en curso. 5. Cuenta regresiva, Pomodoro, trabajo largo, descarga o cronómetro. 6. FPS del juego al frente. 7. Música sonando (portada + ecualizador; con la letra encendida puede ir el renglón). 8. Micrófono en uso (punto). 9. Reloj, con el clima si hay ciudad.
Mientras se habla, el micrófono va antes que todo: su punto rojo no se tapa. Con la isla abierta, grabación y voz se ven junto a la hora; escondida, la raya se pone roja.
Puede haber una segunda burbuja circular a la derecha con la siguiente actividad; una llamada de Discord va siempre ahí, salvo que se esté grabando y la principal sea otra cosa: entonces es la grabación. Los puntos de cámara (verde) y micrófono (naranja) van en el margen derecho.
Con la isla abierta los avisos flotan junto a su borde libre (`hub::view::toast`) y no cambian la vista.

## Ajustes
Apartados con lista lateral (`views::settings::Section`): General, Apariencia, Isla, Atajos, Privacidad, Módulos y Revisión (`hub::review::checks`). Las filas son métodos de `Cx` en `ui.rs` que cortan de arriba del rectángulo que reciben, dentro de `cx.stack(id, r, |cx, k| ..)`, que mide y desplaza: `title`, `note`, `switch`, `link`, `choice`, `knob`, `entry`, `chips`, `buttons`, `item`, `shortcut`. Lo que borra usa `confirm` (dos pasos). Una opción nueva es una línea; no hay que calcular alturas.

## Vistas abiertas (barra de iconos)
La barra lleva Inicio, hasta siete secciones fijadas por el usuario (`Config::bar`, que se ordena arrastrando los iconos), "Más" y Ajustes; la hora aparece si cabe. Una sección sin fijar gana un icono mientras está abierta. "Más" es la rejilla con todas, sus alfileres y el campo del navegador. Un aviso de una sección sin fijar se ve como punto en "Más".

Secciones, en el orden de "Más" (cinco por fila, cada fila de lo mismo): Música, Captura, Convertir, Estante, Portapapeles · Navegador, Chats de IA, Traducir, Clima, Agentes · Tiempo, Calendario, Notas, Notificaciones, Comandos · Control, Sonido, Sistema, Widgets, Ajustes. Además, Inicio, Soltar (al arrastrar) y Bienvenida (una vez).
Rueda del ratón: desplaza listas; sobre la isla compacta cambia el volumen. Arrastrar archivos hacia la isla abre las zonas de soltar: formatos directos, Convertir o Estante. Desde el Estante y desde un resultado se pueden arrastrar afuera.

## Widgets del escritorio
El hilo de `islet-widgets` existe solo si hay alguno puesto, sin pausa, o se están editando (`Desk::needed`). `widget_data.rs` es el único sitio donde se arma su `Data`, y dice qué tipos se ofrecen: los que no tienen de dónde sacar datos no aparecen. Se manda algo, y se mide el sistema, solo mientras `Visible` lo pida; `App::widget_wants` mantiene vivos el mezclador y los aparatos por la misma razón. Una nota se manda con `SaveNote` a cada pausa al escribir; la nueva lleva una marca (`draft`) que `Desk::made` cambia por su número, para que varios guardados sean una sola nota.

La consulta de la GPU se abre la primera vez que alguien mira las gráficas (`Sampler::watch`): cargar los contadores de Windows cuesta de 0.5 a 0.9 s de CPU.

## Privacidad
- Portapapeles solo en memoria; se ignora lo marcado por gestores de contraseñas (`ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory`=0, `Clipboard Viewer Ignore`). Nunca escribir su contenido en registros.
- Estante: guarda rutas, nunca mueve ni borra los archivos originales.

## Agentes
Cada archivo `%LOCALAPPDATA%\Islet\agents\<id>.json` es un `Agent`. `islet agent <id> <working|needs|done> --title T --detail D --project P` lo escribe de forma atómica. El `id` se valida (letras, números, `-`, `_`, máx. 64). No instalar hooks en otras apps: solo documentarlo.

## Pruebas visuales
`islet --shot <vista|compact-...> salida.png [--theme x] [--scale 2]` dibuja con datos de ejemplo, sin abrir ventana ni leer datos reales.

En vivo, siempre con `ISLET_DATA` en una carpeta temporal: `islet --exit-after <s> --probe <archivo>`, sin tocar el ratón ni el foco. Mide CPU (con el nombre de los hilos que gastan), memoria, cuadros y quién recibiría cada clic. Con `ISLET_PRUEBA`:

| Valor | Qué hace |
|---|---|
| (nada) | Abre, cambia de vista y cierra |
| `reposo` | Mide el reposo, cerrada y abierta |
| `musica` | Ecualizador con una canción inventada |
| `convertir` | Arrastra de verdad los archivos de `ISLET_ARCHIVOS="a.png>jpg\|b.png;c.png>unir"` |
| `clima` | Busca Tokyo, la elige y mide el reposo |
| `navegador` | Abre example.com, lo oculta y enciende Sin internet |
| `herramientas` | Clima ampliado, emisoras, traducción y carpeta propia de verdad, y el reposo con todo encendido; sin sonido ni micrófono |
| `ventana` | Sitio, tamaño, arrastre con un puntero inventado, tira, ceder el paso, capturas y ocultarse |
| `control` | Radios, VPN, brillo, mezclador, barra de comandos, notas, relojes y un calendario `.ics` inventado, solo leyendo |
| `aspecto` | Temas, vidrio y escena puestos, abrir y cerrar, y 80 cambios de tema con su memoria |
| `widgets` | Poner, tapar, ver, pausar y quitar widgets con datos inventados |
| `juego` | Contador de FPS sobre un juego inventado, sin pedir administrador |

## Convertidor
Todo ocurre en la PC. Nunca se modifica, sobrescribe ni borra el original; la salida va junto a él con nombre libre (`foto (2).pdf`) y se escribe a un temporal que se renombra al terminar. Cola con progreso, cancelar, abrir carpeta y arrastrar el resultado hacia afuera. Al arrastrar se ofrecen solo los formatos posibles para todos los archivos; "Unir en un PDF" si son varios.

## Privacidad con internet
- Islet no tiene servidor, cuenta ni telemetría. Archivos, capturas, notificaciones, voz y estadísticas **nunca salen de la PC**; un texto, solo al pulsar Traducir.
- De fábrica solo hay red cuando el usuario la pide: **clima** (apagado hasta escribir una ciudad; envía el nombre al buscarla y después coordenadas redondeadas a 0.1°) y **navegador** (abre las páginas que el usuario visita; esas páginas y WebView2 de Microsoft se comportan como en cualquier navegador).
- Apagado hasta aceptar su aviso:
  - **Letra** (lrclib.net): título, artista y duración al cambiar de canción; se guarda en disco para no repetir. Solo si Windows dice que es música o es un reproductor que solo toca música (`lyrics::may_ask`); nunca un título con extensión de archivo, fecha o palabra de reunión. Los navegadores, también el de Islet y sus chats, con permiso aparte: ahí el título es el del video.
  - **Radio**: lo buscado va a radio-browser.info; el reproductor de Windows se conecta a la emisora, que ve la IP. Solo https, con un servidor público (`net::public_host`) y sin listas de reproducción; las redirecciones de la emisora las sigue Windows.
  - **Clima ampliado** (open-meteo.com, dos servidores): coordenadas a 0.1°. Actualizar Islet no lo enciende a quien ya tenía clima. Atribución visible: Open-Meteo (CC BY 4.0) y CAMS.
  - **Traducción** (MyMemory): conserva lo que recibe y sus reglas piden un párrafo por vez. Por eso **un texto es una petición**: `translate::LIMIT` es lo que cabe y nada se parte en varias. Se quitan antes correos, enlaces y números largos. Sin correo ni clave en la petición, aunque daría más cupo.
  - **Chats de IA**: cada sitio con perfil de WebView2 propio en `chats\<id>`, solo sus dominios y los de inicio de sesión, sin descargas de programas, protocolos externos ni contraseñas guardadas. Borrar una sesión renombra antes su carpeta: con el navegador vivo Windows no deja, y no se borra a medias. Islet no lee ni inyecta nada en la página.
- **Calendarios por enlace**: solo si el usuario pega uno. El enlace va del portapapeles al servicio (`HubOut::PasteLink`) sin pasar por `State` ni dibujarse, se guarda cifrado (DPAPI) y solo se siguen redirecciones a servidores de calendario conocidos.
- Ninguna petición lleva nombre, correo, contacto ni identificador del usuario.
- Interruptor "Sin internet" en Ajustes que corta todo, también a medio uso: la emisora calla y lo pedido se cancela.
- El aviso en Ajustes y en el primer inicio debe decir exactamente eso, sin prometer de más: no se puede afirmar que "ningún servidor ve nada" cuando el usuario navega.
- Notificaciones: requieren el permiso de Windows, que da el usuario. Su texto vive en memoria y jamás se registra en disco.
- WebView2 se conecta por su cuenta a Microsoft (SmartScreen, entre otros): el aviso lo dice.
- Office puede conectarse por su cuenta; se le da una copia sin contenido remoto y la vista lo avisa.
- FPS: requiere administrador para leer eventos de presentación (ETW). Un ayudante aparte se eleva solo cuando el usuario lo activa; no inyecta nada en los juegos.
