# Islet

Una isla flotante para Windows 10 y 11. Vive arriba, al centro de la pantalla, o donde la pongas: pequeña cuando no la usas, y se abre al pasar el puntero. Convierte archivos con solo arrastrarlos y muestra tu música, el clima, temporizadores, pendientes, lo que copias, tus notificaciones, el estado de la PC, los FPS de tus juegos y los avisos de tus agentes de programación.

## Abrirla y cerrarla

- **Abrir:** doble clic en `Islet.exe`. No se instala nada ni pide administrador. Si ya está abierta, abrirla otra vez solo la muestra.
- **Salir:** clic derecho sobre la isla, o en su icono junto al reloj de Windows, y **Salir**. También está en Ajustes.
- **Que inicie con Windows:** viene apagado. Se activa en Ajustes o en ese mismo menú. Si después mueves `Islet.exe` de carpeta, apágalo y vuelve a encenderlo.

## Convertir archivos

1. Arrastra uno o varios archivos hacia la isla: se abre con dos zonas, **Convertir** y **Guardar en el estante**.
2. Suéltalos directo sobre un formato, o en Convertir para ver todos los que sirven para esos archivos. Un clic y empieza.
3. Al terminar puedes **Abrir**, mostrar en su carpeta o arrastrar el resultado a otra ventana.

También funciona con **Elegir archivos** en la vista Convertir y con el botón Convertir de cada archivo del Estante.

| De | A |
|---|---|
| Imágenes (JPG, PNG, WebP, HEIC, BMP, TIFF, GIF) | PDF, JPG, PNG, WebP, icono y otros; varias juntas en un PDF |
| PDF | PNG, JPG, texto, Word; unir varios o separar por página |
| Word, Excel, PowerPoint | PDF |
| Audio y video | MP3, MP4 y otros |

- **El original nunca se toca.** Lo nuevo queda junto a él; si el nombre ya existe, se agrega `(2)`.
- PDF, JPG, PNG y demás imágenes no necesitan nada más. Los documentos de Office necesitan tener Office instalado; WebP, audio y video necesitan ffmpeg. Si falta, Islet no ofrece ese formato.
- Word, Excel y PowerPoint son programas de Microsoft y pueden conectarse por su cuenta, igual que cuando los abres tú. Islet trabaja con una copia a la que le quita lo que enlaza a internet y te avisa si quitó algo.

## Gestos y teclas

| Haces esto | Pasa esto |
|---|---|
| Dejar el puntero quieto un instante sobre la isla | Se abre; al alejarlo, se cierra |
| Clic en la isla | Se abre en lo que esté mostrando |
| Arrastrar la isla cerrada (o la abierta, desde un hueco de su barra) | La lleva a otro sitio; se recuerda en cada monitor. Cerca del centro de arriba se pega sola |
| Lanzarla hacia arriba | Se esconde y queda una raya: un clic en ella, o jalarla, la devuelve |
| Jalar un lado de la isla cerrada | La hace más ancha o más angosta |
| Arrastrar un icono de la barra, o un botón de Inicio | Cambia el orden |
| Cruzarla deprisa con el puntero | Se vuelve casi transparente y el clic pasa a lo de abajo; si te detienes, funciona normal |
| Rueda sobre la isla cerrada | Cambia el volumen |
| Rueda sobre una lista | La recorre |
| Arrastrar archivos hacia la isla | Se abre para convertirlos o guardarlos en el Estante |
| Arrastrar un archivo desde el Estante o un resultado desde Convertir | Lo llevas a otra ventana |
| Clic derecho | Menú: Abrir, Esconder arriba, Volver al centro, Fijar en su sitio, Iniciar con Windows, Carpeta de datos, Salir |
| `Ctrl` + `Alt` + `Espacio` | Abre o cierra desde cualquier programa. Se cambia en Ajustes, donde hay más atajos |
| `Ctrl` + `Alt` + `J` | Abre la barra de comandos desde cualquier programa. También se cambia o se quita en Ajustes |
| `Esc` | Cierra; en un campo con texto, primero lo borra |
| Flechas izquierda y derecha | Cambian de vista |
| Flechas arriba y abajo, `RePág`, `AvPág` | Recorren la lista |
| `Tab`, `Entrar` o `Espacio` | Moverse entre botones y usarlos |
| `Supr` | Quita el elemento seleccionado con el teclado |

"Vaciar" pide un segundo clic antes de borrar.

## Qué hay en cada vista

Arriba caben siete iconos además de Inicio, **Más** y Ajustes. En **Más** están todas las secciones: el alfiler de cada una la pone o la quita de la barra.

- **Inicio:** hora, fecha, batería, clima, canción actual, pendientes, el próximo temporizador y una fila con los botones y programas que elijas en Ajustes.
- **Música,** en cuatro pestañas:
  - **Sonando:** portada, avance y controles de lo que suene en cualquier programa que se lo comunique a Windows (Spotify, navegadores y otros). El corazón la guarda en tu lista y la **T** muestra la letra, renglón por renglón; un clic en un renglón lleva la canción hasta ahí. En Ajustes se puede ver también con la isla cerrada.
  - **Radio:** busca emisoras por nombre y guarda las que quieras.
  - **Mis archivos:** toca la música de una carpeta tuya, sin internet.
  - **Me gusta:** tu lista. Vive en esta PC y no cambia nada en Spotify ni en otros servicios.
- **Captura:** una región, la pantalla completa, el texto que se ve (OCR), códigos QR y de barras, un color, o un video de una región o del monitor.
  - Al capturar se abre un editor para señalar, tapar y recortar; en la misma vista eliges **Guardar y copiar** para saltártelo. Al terminar, la isla avisa con la miniatura.
  - Un código **nunca se abre solo**: se ve la dirección completa y el sitio al que lleva, y abrirla es otro clic.
  - Al grabar, la isla muestra tiempo, tamaño, **Pausar** y **Detener**, con un punto rojo. El sonido de la PC y el micrófono vienen apagados; si los apagas a media grabación se cierran en ese momento, y encenderlos vale para la siguiente. En pantalla completa queda una cápsula con el punto y el tiempo; al bloquear la sesión, el micrófono se cierra y el video sigue. Si sales de Islet, suspendes o apagas la PC, el video se termina bien. Al salir con dibujos sin guardar en el editor, se guardan solos con tus capturas.
  - Las capturas van a `Imágenes\Islet` y los videos a `Videos\Islet`, o a las carpetas que elijas. La isla no sale en ellos.
- **Traducir:** un texto escrito ahí, copiado o leído de la pantalla. Cada texto es **un solo envío de unas 450 letras**; si es más largo, un contador lo dice y puedes traducir solo el comienzo.
- **Chats de IA:** ChatGPT, Claude, Gemini, Copilot, Perplexity, DeepSeek, Grok, Mistral y Qwen en una ventana que cuelga de la isla, con tu propia cuenta. Cada uno guarda su sesión aparte; el bote de basura la cierra y borra sus datos (pide un segundo clic; con los chats apagados o sin internet, ahí mismo se borran todas), y el otro botón lo abre en tu navegador.
- **Portapapeles:** lo último que copiaste (hasta 40 elementos). Clic para copiarlo otra vez; puedes fijar, borrar, buscar y hacer un recorte de pantalla. La varita de un texto abre sus **herramientas**: mayúsculas, quitar formato, ordenar renglones, JSON, Base64 y más, con vista previa antes de copiar, y **Traducir**.
- **Estante:** accesos a archivos y carpetas que quieras tener a la mano. Clic para abrir. **Nunca mueve ni borra tus archivos**: solo recuerda dónde están.
- **Tiempo:** temporizadores de 5, 10, 25 y 60 minutos, y recordatorios escritos como los dirías:
  - `10 min té`, `hora y media lavadora`, `en media hora salir`
  - `17:30 llamar a Ana`, `mañana a las 9 dentista`
  - `el viernes a las 5 de la tarde junta`, `5 de enero 10:00 renovar`, `en 3 días a las 9 pagar`

  Ahí mismo están el **Pomodoro** (puede poner No molestar mientras te concentras), el **cronómetro** con vueltas y las **alarmas**: escribe `7:00 gimnasio` y elige los días. Suenan hasta que las paras, las pospones cinco minutos o pasan dos. Mientras suena una, la isla se ve aunque haya algo a pantalla completa o un programa de la lista de ocultarse, y `Ctrl` + `Alt` + `Espacio` la calla.
- **Control:** Wi-Fi, Bluetooth, modo avión, VPN, brillo, No molestar por 30 minutos, 1 o 2 horas o sin plazo, escritorio limpio (oculta los iconos), batería de tus dispositivos Bluetooth, y bloquear, suspender, reiniciar o apagar. Lo que corta el trabajo pide un segundo clic. Si ya tenías No molestar puesto desde Windows, Islet no lo toca.
- **Notas:** se guardan solas mientras escribes. Se buscan, se fijan y, si borras una, puedes deshacerlo; varias seguidas vuelven en orden, y también las alarmas que quites.
- **Calendario:** lo que viene, junto con tus recordatorios, y un aviso 10 minutos antes con el botón **Unirse** si es una videollamada. Lee el enlace secreto iCal de tu calendario (Google, Outlook, iCloud y otros) o un archivo `.ics`. Solo lee: no crea ni cambia eventos.
- **Comandos:** una barra que se maneja entera con el teclado. Está en **Más** y se abre desde cualquier programa con Ctrl+Alt+J; la combinación se cambia o se quita en Ajustes → Atajos. Abre programas, hace cuentas (`18% de 2450`), convierte unidades (`10 km a millas`), pone temporizadores y recordatorios, maneja la isla, captura y graba la pantalla, abre un chat de IA o una emisora si los tienes encendidos, y busca en internet. Con `>` delante, la orden va a una ventana de consola, con tus permisos normales y solo al pulsar Intro.
- **Clima:** apagado hasta que escribes una ciudad y la eliges. Ahora, próximas horas y días, en °C o °F. **Más datos** agrega índice UV, aire, presión, lluvia de las próximas horas, sol, luna y un consejo. Datos de Open-Meteo; los del aire, de CAMS (Copernicus).
- **Navegador:** una ventana chica que cuelga de la isla. Se abre con su icono o escribiendo una búsqueda o dirección en **Más**.
- **Notificaciones:** las de Windows, para verlas, quitarlas o abrir su programa. Viene apagado; al encenderlo, el permiso lo das tú. El aviso compacto solo dice qué programa fue, salvo que enciendas "Mostrar contenido", y respeta No molestar.
- **Sonido:** volumen general y de cada programa, micrófono y cambio de salida de audio.
- **Sistema:** procesador, gráficos, memoria y red, y arriba lo que está en marcha: descargas, trabajos largos y quién usa la cámara o el micrófono. Ahí se encienden los **FPS en juegos**: Windows pide permiso de administrador cada vez, y mientras juegas aparece un contador chico que no recibe clics. Con tarjeta NVIDIA también muestra su temperatura.
- **Widgets:** tarjetas para el escritorio: reloj, clima, música, sistema, pendientes, notas, cronómetro, cuenta atrás, mes con tus eventos, luna, fotos, calculadora, agua, respiración, batería, volumen y tus programas favoritos. Elige uno y se coloca; con **Editar** los arrastras, cambias de tamaño o quitas, y también se pueden pausar. Una nota se guarda sola mientras la escribes en su tarjeta; las de más de 4000 letras se abren en la isla. Quedan detrás de tus ventanas y no gastan nada mientras nadie los ve.
- **Agentes:** qué está haciendo cada agente de programación y cuál te espera.
- **Ajustes,** en siete apartados:
  - **General:** cómo y cuándo se abre, inicio con Windows, reloj, unidades, ciudad y buscador.
  - **Apariencia:** los temas (ver abajo), tamaño del 80 al 130 %, opacidad en reposo, sombra, qué muestra en reposo y el personaje.
  - **Isla:** fijarla, volver al centro, pegarla al borde como muesca, seguir al ratón a otro monitor, ceder el paso, ocultarla en pantalla completa, iconos de la barra, botones y programas de Inicio.
  - **Atajos:** los de todo Windows. Los que dicen "Todavía no está disponible" no hacen nada aún.
  - **Privacidad:** Sin internet, historial del portapapeles, texto de los avisos, no salir en capturas ni grabaciones, y programas ante los que se oculta.
  - **Módulos:** isla lista, que abre la isla en lo que importa en ese momento, notificaciones y órdenes de voz; lo que se conecta a internet (letra, radio, clima ampliado, traducción y chats); cada aviso de la isla por separado (volumen y brillo, Bloq Mayús, idioma del teclado, batería de dispositivos, descargas, trabajos largos, cámara y micrófono, llamada de Discord); sitio del contador de FPS y widgets del escritorio. Lo que sale a internet o usa el micrófono enseña qué implica antes de encenderse.
  - **Revisión:** qué funciona, qué no y por qué, con un botón para arreglarlo donde se puede.

Un punto de color sobre el icono de Tiempo o de Agentes significa que ahí hay algo por atender; rojo en Captura, que se está grabando.

## Órdenes de voz

Vienen apagadas. Al encenderlas en Ajustes, Módulos, aparece un botón en Inicio: **mantenlo pulsado**, habla y suelta. También puedes ponerle un atajo, que igual se mantiene. El micrófono está abierto solo mientras pulsas, con un punto rojo a la vista.

Entiende frases como "pausa", "siguiente", "anterior", "sube el volumen", "silencio", "pon 10 minutos", "captura", "abre Música" o "abre" y el nombre de un programa de los que pusiste en Inicio. No hay órdenes para borrar, cerrar programas ni apagar.

## Temas y personaje

- **De siempre:** Tinta, Aurora, Brasa, Musgo y Papel. **De estación:** Primavera, Verano, Otoño, Invierno, Noche y Mar, con una escena que se mueve despacio mientras la isla está abierta.
- **Tuyos:** **Nuevo** parte del tema que llevas puesto. Elige dos colores y la isla cambia al momento; los demás se calculan para que todo se lea, así que un color difícil puede verse algo distinto. Puedes ponerle una escena o vidrio.
- **Vidrio:** Esmerilado o Líquido dejan ver lo que hay detrás. Gastan más tarjeta de video que el color sólido mientras la isla está abierta, y el Líquido es el que más. Lo compone Windows: Islet no captura ni recibe esa imagen. Se apaga con la batería baja, con el ahorro de energía o si Windows tiene apagados los efectos de transparencia; Ajustes te dice por qué.
- **Compartir:** **Copiar** deja una línea de texto con el nombre y los dos colores, nada más. Quien la reciba usa **Pegar tema**.
- **Personaje:** una islita con cara que vive en la isla. Baila con la música, piensa mientras un agente trabaja o se convierte un archivo, escribe contigo, se alegra cuando termina una descarga o un Pomodoro, se preocupa, se sobresalta con una alarma y se duerme a los cinco minutos sin nada que hacer. Hay tres (Duna, Fumarola y Témpano) y se apaga en Ajustes. Todo sale de lo que la isla ya sabe: no mira qué escribes en otros programas.

## Tus datos

- Islet no tiene servidores, cuentas ni rastreo. Tus archivos, capturas, notas, avisos, lo que copias y tu voz no salen de tu PC; un texto solo sale si pulsas **Traducir**. De fábrica solo se conectan el clima, al elegir ciudad, y el navegador. **Sin internet**, en Ajustes, corta todo de inmediato, incluso una radio que esté sonando.
- Lo demás no se conecta hasta que lo enciendes o lo añades, y dice antes qué envía:

| Función | A quién | Qué recibe | Cuándo |
|---|---|---|---|
| Letra | lrclib.net | Título, artista y duración | Al empezar una canción que no esté guardada, si el reproductor la presenta como música. Con lo que suena en un navegador, el de Islet y sus chats, solo si lo permites aparte. Nunca con nombres de archivo ni de reuniones |
| Radio | radio-browser.info y la emisora | Lo que buscas; la emisora, tu conexión mientras suena | Al buscar y al escuchar |
| Clima ampliado | open-meteo.com | Coordenadas de tu ciudad, redondeadas a unos 11 km | Cada cierto tiempo mientras esté encendido |
| Traducción | MyMemory (Translated, Italia) | El texto, sin correos, enlaces ni números largos. **Lo guarda a largo plazo** y puede reutilizarlo: nada privado | Solo al pulsar Traducir |
| Calendario por enlace | El servidor que lo publica | La petición de siempre: tu enlace secreto | Cada 15 minutos, mientras lo tengas añadido |
| Chats de IA | La empresa de cada chat | Lo que escribas o subas ahí, con tu cuenta | Mientras lo uses |

- Todos ellos ven además tu dirección IP, como cualquier sitio. Islet no les manda tu nombre, tu correo ni ningún identificador.
- Islet no lee ni cambia nada dentro de los chats. Ahí no se guardan contraseñas, no se descargan programas y los enlaces a otros sitios van a tu navegador.
- La voz se reconoce dentro de tu PC con el motor de Windows y no se guarda. Con ella encendida, Islet lee los nombres de tus programas para poder abrirlos; un acceso directo a un guion o a una orden de consola no se abre por voz.
- El servicio del clima (Open-Meteo) recibe la ciudad que escribes y después sus coordenadas redondeadas. Las páginas que abres reciben tu visita, como en cualquier navegador. El navegador usa el motor de Edge (WebView2), que por su cuenta se conecta a Microsoft, entre otras cosas para revisar si un sitio es peligroso.
- El enlace secreto de un calendario es como una contraseña. Islet lo guarda cifrado con tu usuario de Windows, no lo vuelve a mostrar, lo quita de su historial del portapapeles y se lo pide cada 15 minutos solo al servidor que lo publica. Un archivo `.ics` no usa internet.
- Descargas, trabajos, teclado, llamadas y quién usa la cámara o el micrófono se miran en la PC: no se guardan ni salen de ella, y nunca se abre la cámara ni el micrófono.
- Las notificaciones viven solo en la memoria: no se guardan ni se registran.
- El historial del portapapeles vive solo en la memoria y desaparece al cerrar Islet. Se ignora lo que los gestores de contraseñas marcan como privado; una contraseña copiada de un sitio que no la marque **sí** aparecería. Se puede apagar en Ajustes.
- Ajustes, temas, widgets (con sus fechas, la carpeta de fotos y los vasos de agua), ciudad del clima, pendientes, recordatorios, notas, alarmas, calendarios, qué programas abres desde la barra de comandos o por voz (se borra en Privacidad), rutas del Estante, datos del navegador, sesiones de los chats, letras ya encontradas, emisoras, canciones que te gustan, últimos colores y avisos de agentes se guardan en `%LOCALAPPDATA%\Islet`. Si el archivo de ajustes, de temas o de widgets se daña, Islet rescata lo que puede y deja una copia terminada en `.bak`.

## Avisos de un agente de programación

Cualquier programa o script puede avisar a la isla con una orden:

```
D:\Proyectos\Proyecto-Islet\Islet.exe agent <id> <estado> --title "..." --detail "..." --project "..."
```

- `<id>`: un nombre para ese agente. Letras, números, `-` y `_`, máximo 64. Repetir el mismo `id` actualiza su aviso.
- `<estado>`: `working` (trabajando), `needs` (te espera) o `done` (terminó).
- `--title`, `--detail` y `--project` son opcionales. Si los omites, se conservan el título y el proyecto anteriores; el detalle se borra.

```
Islet.exe agent tienda working --title "Rehaciendo la portada" --project Tienda
Islet.exe agent tienda needs --detail "Quiere instalar dependencias"
Islet.exe agent tienda done
```

Los avisos `done` se quitan a los 10 minutos y los demás a las 24 horas sin cambios. Es solo un aviso: el permiso se da en el programa del agente, no en la isla.

Para que Claude Code avise solo, este bloque iría en tu `.claude\settings.json`. Islet **no** lo agrega por su cuenta, y este ejemplo no se ha probado con Claude Code:

```json
{
  "hooks": {
    "Notification": [{ "hooks": [{ "type": "command", "command": "D:/Proyectos/Proyecto-Islet/Islet.exe agent claude needs --title \"Claude te espera\"" }] }],
    "Stop": [{ "hooks": [{ "type": "command", "command": "D:/Proyectos/Proyecto-Islet/Islet.exe agent claude done --title \"Claude terminó\"" }] }]
  }
}
```

## Límites

- "Ocultar en capturas" es para la isla: los widgets del escritorio sí salen.
- Sobre un fondo animado (Wallpaper Engine, Lively) las tarjetas de los widgets son de color liso, sin vidrio.
- Está en un monitor a la vez. Arrástrala a otro, o enciende **Seguir al ratón** en Ajustes.
- "Ocultar en capturas" funciona desde Windows 10 versión 2004, y algunas grabadoras de tarjeta de video se niegan a grabar mientras está encendido. Una foto a la pantalla con el teléfono la muestra igual.
- El modo avión de Islet apaga Wi-Fi, Bluetooth y datos móviles, y al quitarlo enciende los que apagó; no mueve el interruptor de avión de Windows. Si enciendes una a mano, las demás siguen apagadas hasta que lo quites, y si alguna no responde se queda puesto para volver a intentarlo.
- No todos los monitores externos dejan cambiar su brillo desde la PC, y al buscarlos alguno puede parpadear: por eso se buscan solo cuando lo pides.
- Las descargas se ven en la carpeta Descargas; el tamaño total no lo dice el navegador hasta que terminan.
- Los recordatorios y las alarmas suenan únicamente si Islet está abierta y la PC encendida. Los que vencieron mientras estaba cerrada se muestran al abrirla.
- No entiende recordatorios que se repiten ("todos los lunes"): lo dice en vez de inventar una fecha.
- La canción y sus controles dependen de lo que cada reproductor le comunique a Windows.
- La letra depende de lo que haya en lrclib.net y de que el reproductor diga que es música y por dónde va la canción.
- La radio solo toca emisoras con conexión segura (https).
- Las órdenes de voz necesitan el reconocimiento de voz de Windows en tu idioma; si falta, Islet te lo dice.
- Si otro programa satura la tarjeta de video, un video grabado puede perder cuadros; el tiempo y el sonido siguen bien.
- Algunos chats pueden negar el inicio de sesión en ventanas como esta: para eso está el botón de tu navegador.
- Si otro programa ya usa uno de los atajos, la isla funciona sin él y Ajustes te avisa.
- El contador de FPS se ve en juegos en ventana sin bordes o pantalla completa normal; en pantalla completa exclusiva el juego tapa todo. Los FPS generados por la tarjeta (Frame Generation) pueden no contarse.
- Quien pueda escribir en la carpeta de `Islet.exe` podría cambiarlo antes de que aceptes el permiso de administrador de los FPS. En una PC compartida, conviene moverlo a `Archivos de programa`.
- Un PDF hecho a propósito para no terminar nunca puede dejar un núcleo ocupado hasta cerrar Islet, aunque canceles.
- `Islet.exe` no está firmado; Windows podría mostrar una advertencia si lo copias a otra PC.

## Compilar y revisar

`.\construir.ps1` compila y actualiza `Islet.exe` (cierra Islet antes). `.\construir.ps1 test --workspace` corre las pruebas. El diseño está en `DISENO.md` y las imágenes de todas las vistas en `vistas\app`.
