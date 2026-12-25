# VortexSync

**Reproductor de video y música de escritorio escrito 100 % en Rust**, con estética neo-brutalista oscura, descargas de YouTube integradas, letras sincronizadas desde [LRCLIB](https://lrclib.net/) y una biblioteca local indexada en SQLite.

Sin Electron, sin navegador incrustado, sin runtime web: la interfaz se dibuja de forma nativa con [`egui`/`eframe`](https://github.com/emilk/egui) sobre OpenGL (`glow`), y la reproducción se delega en `mpv` (motor de audio y reloj maestro) y `ffmpeg` (video y postprocesado de audio), invocados siempre como procesos separados a través de `Command::new`, nunca mediante un shell.

> **Descarga directa (Windows x64):** [`VortexSync.exe` en la última release](https://github.com/Illuzzi-code/VortexSync/releases/latest).

---

## Características

- **Escenario de reproducción** con controles flotantes, barra de progreso con marcadores, y tres vistas intercambiables: **video**, **portada** y **letras a pantalla completa**.
- **Panel de letras en tiempo real**: resaltado de la línea activa, desplazamiento automático, clic en cualquier línea para saltar a ese instante, control de tamaño de letra y compensación manual de sincronía (`±ms`, con reinicio a 0).
- **LRCLIB integrado**: consulta exacta (`/api/get`), búsqueda estructurada y búsqueda libre (`/api/search`); prefiere letra sincronizada (LRC) y recurre a letra plana o instrumental si no hay LRC. Caché offline en SQLite (incluidos los resultados negativos) y **búsqueda/corrección manual** desde el panel o desde el menú contextual de la biblioteca.
- **Buscador de YouTube con miniaturas**: pestaña `YOUTUBE` con búsqueda real (`yt-dlp` + `ytsearch8:`) que muestra tarjetas con miniatura, título, canal, duración, visitas y estado en vivo antes de descargar; permite elegir el formato, `DESCARGAR` a la cola con un clic o `VER EN YOUTUBE` en el navegador.
- **Descargas de YouTube**: pega una URL o escribe una búsqueda (`ytsearch1:`), elige calidad (`MP3 320`, `M4A 256`, `VIDEO 1080P`, `VIDEO 720P`, `VIDEO BEST`), cola con concurrencia limitada, progreso en tiempo real (bytes, velocidad, ETA), reintentos automáticos (hasta 3), cancelación limpia, reintento manual y opción **AUTOPLAY** («Reproducir al terminar»). Lo descargado se guarda en la biblioteca y se importa automáticamente al índice.
- **Biblioteca local indexada**: escaneo de carpetas en busca de audio y video, búsqueda instantánea, filtros (todos / audio / video / con letras), miniaturas y portadas perezosas con caché LRU en memoria y en disco, y arrastrar y soltar archivos o carpetas sobre la ventana para indexarlos.
- **Mini-reproductor** compacto (452×190), siempre encima, con transporte, barra de progreso, volumen, repetición, marcador y cierre.
- **Perfiles de rendimiento** conmutables al instante: `ULTRA LOW`, `BALANCED` y `BRUTAL GPU`.
- **Listas virtualizadas** (`ScrollArea::show_rows`): la biblioteca y las letras solo dibujan las filas visibles.
- **Interfaz y documentación en español**, con atajos de teclado para todo lo esencial.

---

## Interfaz

```
┌────────────────────────────────────────────────────────────────────────────────────┐
│ V//S VORTEXSYNC   [estado de herramientas]         [perfil] [MINI] [AJUSTES]       │
├──────────────────────────┬───────────────────────────────────┬─────────────────────┤
│ BIBLIOTECA               │  ESCENARIO                        │ LETRAS YOUTUBE DESC.│
│ búsqueda · filtros       │  video / portada / letras         │ línea activa        │
│ lista virtualizada       │  controles flotantes              │ miniaturas · cola   │
│ portadas + badges        │  scrubber con marcadores          │ offset ±ms · búsqueda│
├──────────────────────────┴───────────────────────────────────┴─────────────────────┤
│ TRANSPORTE · progreso · volumen · repetición · marcadores · vista                 │
└────────────────────────────────────────────────────────────────────────────────────┘
```

- **Panel izquierdo**: biblioteca local.
- **Centro**: escenario del reproductor.
- **Panel derecho**: pestañas `LETRAS`, `YOUTUBE` (buscador con miniaturas) y `DESCARGAS` (esta última muestra el número de descargas activas).
- **Barra inferior**: transporte, volumen, repetición, marcadores y vista.

---

## Arquitectura

Un único crate (`vortexsync`) con `src/lib.rs` (núcleo reutilizable por las pruebas) y `src/main.rs` (arranque).

| Módulo | Responsabilidad |
| --- | --- |
| `src/main.rs` | Rutas, configuración, runtime `tokio`, ventana `eframe` con render por hardware y reintento automático en modo software, icono procedural. |
| `src/app.rs` | Estado central `VortexApp`, manejo de eventos, atajos, cola derivada del filtro activo, auto-avance, guardado diferido de configuración, modo mini. |
| `src/config.rs` | `AppConfig` (JSON), `AppPaths`, perfiles de rendimiento. |
| `src/model.rs` | Tipos de dominio: `Track`, `QualityPreset`, `PlayerAction`, `StageMode`, `RepeatMode`, filtros… |
| `src/events.rs` | `AppEvent` y `EventSink` (canal `tokio` → repintado de egui). |
| `src/media/mpv.rs` | Cliente `mpv` por IPC JSON (tubería con nombre en Windows, socket Unix en el resto), snapshot de reproducción compartido. |
| `src/media/video.rs` | Decodificación de video con `ffmpeg` a RGBA crudo, sincronizada con el reloj de `mpv`. |
| `src/media/tools.rs` | Detección de `yt-dlp`, `ffmpeg`, `ffprobe` y `mpv` (variable de entorno → carpeta local `bin/` → `PATH`); descarga controlada de `yt-dlp`. |
| `src/lyrics/lrc.rs` | Parser LRC tolerante: múltiples timestamps, metadatos, `offset`, timestamps por palabra, ordenación estable, línea activa y salto con offset. |
| `src/lyrics/lrclib.rs` | Cliente HTTP de LRCLIB, errores tipados y `pick_best`. |
| `src/lyrics/mod.rs` | Caché SQLite de letras, resolución automática, búsqueda manual. |
| `src/library/` | Índice SQLite (`db.rs`), metadatos con `lofty` y metadatos de YouTube (`meta.rs`), portadas y miniaturas (`covers.rs`), escaneo e importación (`mod.rs`). |
| `src/downloads/mod.rs` | Gestor de descargas: cola, concurrencia, reintentos, cancelación, parseo de progreso `VXPROG\|…`. |
| `src/youtube.rs` | Búsqueda en YouTube con `yt-dlp` (`--flat-playlist --dump-json`), parseo y deduplicado de resultados, descarga/caché en disco y redimensionado de miniaturas. |
| `src/ui/` | Tema neo-brutalista, widgets propios, cachés de texturas y cada panel (topbar, player, lyrics, search, downloads, library, settings, mini, right_panel). |

### Decisiones de diseño

- **Reproductor**: `mpv` se lanza como proceso hijo y se controla por IPC JSON; su `time-pos` es el reloj maestro. Si `mpv` no está disponible, la interfaz lo indica y permite reproducir en cuanto se instale.
- **Video**: `ffmpeg` decodifica a RGBA crudo al tamaño y FPS del perfil activo; la app toma el último fotograma y lo sube como textura, descartando el resto para no acumular latencia. La sesión se reinicia al cambiar de pista, al buscar manualmente o si se detecta deriva.
- **Letras**: `active_line(t, offset)` evalúa `t − offset`, de modo que un offset positivo retrasa la letra; `seek_time_secs(i, offset)` devuelve el instante de reproducción correspondiente a una línea, de forma que clic y resaltado son coherentes.
- **Seguridad**: ninguna invocación externa pasa por un shell; las herramientas se buscan por ruta absoluta y los argumentos van separados. En `src/` no se usa `unwrap()` en código de producción (los `expect` existentes están dentro de módulos `#[cfg(test)]`).
- **Sin bloqueos en la UI**: descargas, letras, escaneo, portadas e instalación de herramientas corren en el runtime `tokio` y comunican resultados mediante `AppEvent`.

---

## Dependencias externas

VortexSync es 100 % Rust, pero usa tres herramientas de línea de comandos:

| Herramienta | Uso | ¿Obligatoria? |
| --- | --- | --- |
| `mpv` | Motor de reproducción de audio y reloj maestro. | Sí para reproducir. |
| `ffmpeg` + `ffprobe` | Decodificación de video y extracción/remux de audio en descargas. | Sí para video y descargas. |
| `yt-dlp` | Búsqueda en YouTube (pestaña `YOUTUBE`) y descargas. | Sí para buscar y descargar. |

### Windows

```powershell
# Con winget
winget install --id=Gyan.FFmpeg -e
winget install --id=mpv.net -e          # o descarga mpv desde https://mpv.io/installation/
winget install --id=yt-dlp.yt-dlp -e
```

También puedes descargar los binarios manualmente:

- `yt-dlp`: <https://github.com/yt-dlp/yt-dlp/releases> (`yt-dlp.exe`). **Desde Ajustes → HERRAMIENTAS EXTERNAS → INSTALAR YT-DLP** la app lo descarga sola en su carpeta `bin/`.
- `ffmpeg`/`ffprobe`: <https://www.gyan.dev/ffmpeg/builds/> o <https://github.com/BtbN/FFmpeg-Builds/releases>.
- `mpv`: <https://mpv.io/installation/> (en Windows, `mpv.exe` + sus DLL).

Asegúrate de que las tres estén en el `PATH`, o coloca los ejecutables en la carpeta `bin/` de datos de la app (`%APPDATA%\VortexSync\bin`), o indica su ruta con las variables de entorno de la sección siguiente.

### Linux

```bash
# Debian / Ubuntu
sudo apt install ffmpeg mpv yt-dlp

# Fedora
sudo dnf install ffmpeg mpv yt-dlp

# Arch
sudo pacman -S ffmpeg mpv yt-dlp
```

### macOS

```bash
brew install ffmpeg mpv yt-dlp
```

### Cómo se detectan

Para cada herramienta se busca en este orden:

1. Variable de entorno (`VORTEXSYNC_YTDLP`, `VORTEXSYNC_FFMPEG`, `VORTEXSYNC_FFPROBE`, `VORTEXSYNC_MPV`).
2. Carpeta local `bin/` dentro del directorio de datos de VortexSync.
3. `PATH` del sistema (en Windows también se aceptan `.cmd`).
4. Para `ffprobe`, además, se busca junto al `ffmpeg` detectado.

Si instalas una herramienta con la app abierta, pulsa **Ajustes → HERRAMIENTAS EXTERNAS → REFRESCAR**.

### Toolchain de Rust

- Rust estable 1.81 o superior (`rustup` recomendado).
- En Windows, el toolchain MSVC (`rustup default stable-msvc`) y los Build Tools de Visual Studio con el SDK de Windows.
- En Linux, las dependencias de compilación de egui/winit: `libx11-dev`, `libxcb1-dev`, `libxkbcommon-dev`, `libgl1-mesa-dev`, `libwayland-dev`, `libssl-dev` y `pkg-config` (o equivalentes de tu distribución). `rusqlite` viene con SQLite embebido (`bundled`).
- En macOS, las herramientas de línea de comandos de Xcode.

---

## Compilación y ejecución

```bash
# Desarrollo
cargo run

# Compilación optimizada (LTO fino, sin panics desenrollados, binario recortado)
cargo run --release
```

El binario resultante queda en `target/release/vortexsync` (o `target\release\vortexsync.exe` en Windows). El ejecutable es autocontenido (no necesita Rust instalado para funcionar), pero sigue usando `mpv`, `ffmpeg`/`ffprobe` y `yt-dlp` del sistema o de `%APPDATA%\VortexSync\bin`.

### Ejecutable para Windows (`.exe`)

```powershell
cargo build --release
Copy-Item .\target\release\vortexsync.exe .\dist\VortexSync.exe
```

- `dist\VortexSync.exe` es un binario nativo de Windows x64 que abre la interfaz directamente (sin consola). Puedes copiarlo a cualquier carpeta o acceso directo.
- Para buscar y descargar en YouTube, y para reproducir, deja `mpv.exe`, `ffmpeg.exe`, `ffprobe.exe` y `yt-dlp.exe` en `%APPDATA%\VortexSync\bin` o en el `PATH` (VortexSync los detecta al arrancar; también puedes indicar sus rutas con las variables `VORTEXSYNC_*`).
- La configuración, la base de datos y las cachés se guardan en `%APPDATA%\VortexSync`.

Al arrancar, VortexSync intenta crear la ventana con **aceleración por hardware** (`eframe::HardwareAcceleration::Preferred`, render `glow`). Si falla, reintenta automáticamente con **render por software** (`Off`) antes de mostrar un error fatal.

### Variables de entorno

| Variable | Efecto |
| --- | --- |
| `VORTEXSYNC_DATA_DIR` | Cambia el directorio de datos (configuración, base de datos, cachés, `bin/`). La biblioteca por defecto pasa a ser `<datos>/library`. Muy útil para pruebas aisladas o instalaciones portables. |
| `VORTEXSYNC_LIBRARY_DIR` | Sobrescribe la carpeta de biblioteca/destino de descargas al arrancar. |
| `VORTEXSYNC_PROFILE` | Fuerza el perfil de rendimiento: `ultra` (o `ultra_low`, `low`), `balanced` (o `bal`) o `brutal` (o `brutal_gpu`, `gpu`). |
| `VORTEXSYNC_YTDLP` | Ruta al ejecutable de `yt-dlp`. |
| `VORTEXSYNC_FFMPEG` | Ruta al ejecutable de `ffmpeg`. |
| `VORTEXSYNC_FFPROBE` | Ruta al ejecutable de `ffprobe`. |
| `VORTEXSYNC_MPV` | Ruta al ejecutable de `mpv`. |
| `RUST_LOG` | Nivel de log de la app (por defecto `info`). |

---

## Perfiles de rendimiento

Se cambian en **Ajustes → PERFIL DE RENDIMIENTO** (o con `VORTEXSYNC_PROFILE`). El perfil afecta a la interfaz al instante; la concurrencia de descargas y los hilos del runtime se fijan al arrancar.

| | `ULTRA LOW` | `BALANCED` (por defecto) | `BRUTAL GPU` |
| --- | --- | --- | --- |
| FPS de interfaz | 15 | 30 | 60 |
| Video | 320×180 @ 15 FPS | 640×360 @ 24 FPS | 960×540 @ 30 FPS |
| Portada completa | 480 px | 640 px | 800 px |
| Miniaturas (tamaño / caché) | 96 px / 64 | 128 px / 160 | 160 px / 320 |
| Caché de portadas | 6 | 16 | 32 |
| Descargas simultáneas | 1 | 2 | 2 |
| Sombras duras y animaciones | No | Sí | Sí |
| Hilos del runtime | 1 | 2 | 2 |

Al cambiar de perfil se reconstruyen las cachés de texturas y, si estás en la vista de video, la sesión de decodificación se reinicia en la posición actual con la nueva resolución.

---

## Uso

### Biblioteca

- Al arrancar se escanea la carpeta de biblioteca (por defecto `Música/VortexSync`; ver rutas más abajo). También puedes pulsar **REESCANEAR** en el panel o **Ajustes → ESCANEAR AHORA**.
- **Buscar**: escribe en el campo de búsqueda para filtrar al instante por título, artista, álbum o nombre de archivo.
- **Filtros**: `TODOS`, `AUDIO`, `VIDEO` y `LETRAS` (pistas con letra disponible).
- **Reproducir**: clic en una fila. La cola de reproducción se construye con la lista filtrada visible; el avance automático y la repetición (`OFF → ALL → ONE`) actúan sobre ella.
- **Menú contextual** (clic derecho): `REPRODUCIR`, `BUSCAR LETRA…` (abre la búsqueda manual en LRCLIB) y `QUITAR DEL ÍNDICE` (no borra el archivo del disco).
- **Arrastrar y soltar**: suelta archivos o carpetas de audio/video sobre la ventana para indexarlos tal cual, sin copiarlos ni moverlos.
- Los badges indican si la pista tiene letra sincronizada/plana, si es video y si proviene de YouTube.

### Reproducción y escenario

- La barra inferior concentra transporte, volumen, repetición, marcadores y cambio de vista.
- En el escenario puedes alternar entre **video**, **portada** y **letras** (botón de vista, tecla `V` o teclas `1`/`2`/`3`).
- La barra de progreso muestra marcas coral en los **marcadores** guardados por pista (`B` o botón de marcador). Pasa el cursor por encima para previsualizar el tiempo y haz clic o arrastra para buscar.
- El **modo foco** (`H`) oculta los paneles laterales para dejar solo el escenario y los controles.
- **Pantalla completa** (`F11`); `Esc` sale de pantalla completa o del modo foco.

### Letras

- VortexSync busca automáticamente la letra en LRCLIB al cargar una pista, normalizando títulos típicos de YouTube (`(Official Video)`, `[Lyrics]`, etc.) y usando artista, título, álbum y duración.
- Estados posibles: **sincronizada** (LRC), **solo texto plano**, **instrumental**, **no encontrada** o **error** (con botón `REINTENTAR EN LRCLIB`).
- En el panel `LETRAS`:
  - `A−` / `A+` ajustan el tamaño de letra (se guarda en la configuración).
  - `−50 ms` / `+50 ms` / `0` ajustan o reinician el desfase de sincronía (se conserva por pista durante la sesión).
  - `ACTUALIZAR` vuelve a consultar LRCLIB para la pista actual.
  - Clic en cualquier línea sincronizada salta a ese instante.
  - `BUSCAR…` (o `BUSCAR LETRA MANUAL` cuando no hay resultado) abre el buscador en LRCLIB para elegir otra versión entre los resultados (con insignias de sincronizada/texto plano/instrumental); la letra elegida queda cacheada.
- En la vista de letras a pantalla completa se muestran las líneas anterior y siguiente a la activa; también son clicables.
- Las letras se guardan en SQLite, por lo que funcionan sin conexión una vez resueltas.

### Buscar en YouTube (pestaña `YOUTUBE`)

1. Abre la pestaña `YOUTUBE` del panel derecho (o pulsa `BUSCAR EN YOUTUBE` en la biblioteca vacía / escenario vacío).
2. Escribe artista, canción o título y pulsa `BUSCAR` (o `Enter`). La búsqueda usa `yt-dlp` con `ytsearch8:` y devuelve hasta 8 resultados.
3. Cada tarjeta muestra la **miniatura** (16:9, descargada en segundo plano, redimensionada y cacheada en disco), el **título**, el **canal**, la **duración**, las **vistas** y una insignia `EN VIVO` si es una transmisión en directo. Los resultados se deduplican por identificador de vídeo.
4. Elige arriba el formato de descarga (`MP3 320`, `M4A 256`, `VIDEO 1080P`, `VIDEO 720P`, `VIDEO BEST`) y `AUTOPLAY: SÍ/NO`; la insignia de cada tarjeta indica el formato activo (cian para audio, magenta para vídeo).
5. Pulsa `DESCARGAR` para añadir ese vídeo a la cola (la app cambia a `DESCARGAS` y muestra un aviso) o `VER EN YOUTUBE` para abrirlo en el navegador.

- Si `yt-dlp` no está instalado, la pestaña lo indica con un aviso y un botón `ABRIR AJUSTES`; si falta `ffmpeg`, se pueden ver resultados pero no descargar.
- Las miniaturas se guardan en `<datos>/cache/thumbs/yt-<id>.jpg` y se piden a `i.ytimg.com` con una URL de respaldo (`mqdefault.jpg`); si fallan, la tarjeta muestra las iniciales del título y «SIN MINIATURA».
- Una búsqueda nueva cancela la anterior; las respuestas antiguas que lleguen tarde se ignoran (control de secuencia por petición).

### Descargas de YouTube

1. Abre la pestaña `DESCARGAS` del panel derecho (o el botón «Descargar de YouTube» del escenario vacío, o el campo de la propia pestaña).
2. Pega una URL de YouTube o escribe una búsqueda («artista canción») y pulsa `DESCARGAR` (o `Enter`).
3. Elige el preset de calidad: `MP3 320`, `M4A 256`, `VIDEO 1080P`, `VIDEO 720P`, `VIDEO BEST` (MKV con el mejor video+audio disponible).
4. Opcionalmente activa `AUTOPLAY: SÍ` para que la pista empiece a sonar en cuanto termine e importe.
5. Cada tarjeta de la cola muestra estado, intentos, progreso, velocidad y ETA; permite `CANCELAR`, `REINTENTAR` (si falló o se canceló) o `QUITAR`.

Detalles:

- Las descargas se ejecutan con `yt-dlp` (`--no-playlist`, `--no-config`, sin solicitar entrada interactiva) y se guardan directamente en la carpeta de biblioteca con el nombre `<título> [<id>].<extensión>`. Al terminar se importan al índice como pistas de origen YouTube (con su miniatura como portada) y se precarga la letra automáticamente.
- Si `yt-dlp` no está instalado, Ajustes ofrece descargarlo desde las releases oficiales de GitHub a la carpeta `bin/` de la app.
- `LIMPIAR TERMINADAS` retira de la cola los trabajos finalizados; `LIMPIAR` (junto al campo) vacía la entrada.
- Para cancelar todo al cerrar, VortexSync detiene las descargas activas y sus procesos hijos.

### Mini-reproductor

- Actívalo con `M` o con `MINI` en la barra superior: la ventana pasa a 452×190, sin bordes de redimensionado, y permanece siempre encima.
- Incluye título/artista, `ABRIR` (vuelve a la ventana normal), transporte (`|<`, `PLAY/PAUSA`, `>|`), volumen (`-`/`+`), barra de progreso con marcadores, tiempos, estado, repetición, `MARCA` y `CERRAR` (cierra la app).

### Ajustes

- **Perfil de rendimiento** con tarjetas y métricas.
- **Biblioteca y descargas**: ruta actual, `CAMBIAR CARPETA…`, `ESCANEAR AHORA`, `RECARGAR PORTADAS`.
- **Herramientas externas**: estado de `yt-dlp`, `ffmpeg` y `mpv`, `REFRESCAR` e `INSTALAR/REINSTALAR YT-DLP`.
- **Atajos de teclado**.

---

## Atajos de teclado

Actúan en la ventana principal cuando el foco no está en un campo de texto y no hay un modal abierto.

| Tecla | Acción |
| --- | --- |
| `Espacio` | Reproducir / pausar |
| `←` / `→` | Retroceder / avanzar 5 segundos |
| `Mayús` + `←` / `→` | Pista anterior / siguiente |
| `↑` / `↓` | Volumen +5 / −5 |
| `M` | Alternar mini-reproductor |
| `V` | Ciclar vista: video → portada → letras |
| `1` / `2` / `3` | Vista video / portada / letras |
| `H` | Modo foco (oculta paneles laterales) |
| `B` | Añadir marcador en la posición actual |
| `F11` | Pantalla completa |
| `Esc` | Salir de pantalla completa o del modo foco |
| `Enter` (en campos de descarga, búsqueda de YouTube y búsqueda manual) | Enviar |

Además: clic en una línea de letra sincronizada para saltar a ella; mantén pulsado el botón del ratón sobre la barra de progreso para arrastrar y buscar; `Enter` envía la descarga, la búsqueda en YouTube o la búsqueda manual.

---

## Datos y almacenamiento

Directorio de datos: `%APPDATA%\VortexSync` en Windows, `~/.local/share/VortexSync` en Linux (según `dirs::data_dir`) y `~/Library/Application Support/VortexSync` en macOS. Se puede cambiar con `VORTEXSYNC_DATA_DIR`.

```
<datos>/
├─ config.json          # configuración (perfil, volumen, carpeta, letra…)
├─ library.db           # SQLite: tracks, lyrics_cache, markers
├─ bin/                 # yt-dlp descargado por la app (si se usa)
├─ cache/
│  ├─ covers/           # portadas completas en caché (jpg)
│  └─ thumbs/           # miniaturas en caché (jpg): portadas (<hash>.jpg) y YouTube (yt-<id>.jpg)
├─ tmp/                 # archivos temporales de descargas (metadatos)
└─ library/             # solo si se usa VORTEXSYNC_DATA_DIR
```

La biblioteca por defecto es `Música/VortexSync` (`~/Music/VortexSync` en Linux/macOS), o `<datos>/library` si `VORTEXSYNC_DATA_DIR` está definido. Ahí se guardan las descargas de YouTube y desde ahí se escanea la biblioteca; puedes cambiarla en Ajustes o con `VORTEXSYNC_LIBRARY_DIR`.

La configuración se guarda de forma diferida (≈1 s tras el último cambio) y al cerrar la aplicación.

---

## Pruebas

```bash
# Todas las pruebas (unitarias + integración)
cargo test

# Solo el parser LRC
cargo test --test lrc_tests

# Solo el cliente LRCLIB (servidor HTTP local simulado)
cargo test --test lrclib_tests

# Prueba real contra https://lrclib.net (requiere Internet)
cargo test --test lrclib_tests -- --ignored

# Pruebas de humo con las herramientas reales instaladas (ffmpeg, ffprobe, mpv, yt-dlp)
# La descarga de YouTube requiere además Internet.
cargo test --test tools_smoke -- --ignored --nocapture --test-threads=1

# Comprobación rápida de tipos sin generar binarios
cargo check --all-targets
```

Cobertura actual:

- **Unitarias** (`src/`): perfiles de rendimiento, parseo de progreso y metadatos de descargas, utilidades de formato/hash (incluido `fmt_views` en español), normalización de títulos de YouTube, fusión de pistas, `pick_best`, formato de tiempos, parseo de la búsqueda de YouTube (`--flat-playlist --dump-json`), selección de miniatura y saneado de identificadores de caché, etc.
- **`tests/lrc_tests.rs`**: metadatos, múltiples timestamps por línea, ordenación estable, timestamps de palabra, horas y decimales con coma, tolerancia a basura, límites de `active_line`, offsets positivos/negativos y coherencia de `seek_time_secs` con offset.
- **`tests/lrclib_tests.rs`**: contra un servidor HTTP/1.1 local simulado (tokio + `TcpListener`): parámetros de `/api/get`, omisión de parámetros opcionales, 404 → búsqueda estructurada → búsqueda libre, preferencia por letra sincronizada, ignorado de registros vacíos, parseo de `search`, errores HTTP/JSON/red y `pick_best`; más una prueba real opcional marcada `#[ignore]`.
- **`tests/tools_smoke.rs`** (todas `#[ignore]`): detección de las herramientas reales en las rutas por defecto, reproducción completa con `mpv` por IPC (carga, avance, seek, pausa, volumen y fin de pista), pipeline de video con `ffmpeg` (generación de clip, `ffprobe` y entrega de frames sincronizados), descarga real de YouTube con `yt-dlp` + `ffmpeg` (MP3, miniatura y metadatos) y búsqueda real en YouTube + descarga de miniatura con caché en disco (`run_search`, `spawn_fetch_thumb`).

---

## Limitaciones y notas

- `mpv`, `ffmpeg` y `yt-dlp` deben estar instalados para reproducir, descargar y decodificar video. VortexSync detecta su ausencia y muestra avisos con accesos directos a Ajustes, pero no los empaqueta (salvo la descarga de `yt-dlp` bajo petición).
- La decodificación de video usa `ffmpeg` por tubería a RGBA crudo, sin aceleración por hardware específica; la vista de video es la que más CPU consume. Si notas tirones, baja al perfil `BALANCED` o `ULTRA LOW`. La reproducción de audio con `mpv` es independiente y ligera.
- El cambio de concurrencia de descargas y de hilos del runtime de un perfil se aplica al reiniciar la app; el resto de parámetros se aplican al momento.
- La pestaña `YOUTUBE` usa `ytsearch8:` y muestra hasta 8 resultados; el campo directo de `DESCARGAS` sigue usando `ytsearch1:` (primer resultado). Las descargas no usan cookies de sesión; contenido con restricciones de edad, privado o con DRM puede fallar y mostrarse como error en la cola.
- `dist\VortexSync.exe` no incluye `mpv`, `ffmpeg` ni `yt-dlp` dentro del binario: debe encontrar esas herramientas en `%APPDATA%\VortexSync\bin`, en el `PATH` o en las variables `VORTEXSYNC_*`.
- La calidad «VIDEO BEST» puede producir archivos grandes y en MKV; la reproducción dependerá de los códecs incluidos en tu compilación de `mpv`.
- En Windows, la aceleración por hardware requiere drivers OpenGL razonables; si el contexto falla, la app reintenta automáticamente en modo software.

---

## Aviso legal

VortexSync es una herramienta técnica de reproducción y organización de contenido local. **No aloja, distribuye ni promueve contenido protegido por derechos de autor.**

- Descargar material de YouTube o de cualquier otra plataforma solo es lícito cuando el contenido es de dominio público, está bajo una licencia que lo permita, cuentas con autorización expresa del titular o lo ampara la legislación aplicable en tu jurisdicción (por ejemplo, copia privada o uso legítimo). Tú eres el único responsable del uso que hagas de las descargas y de respetar los Términos del Servicio de la plataforma y las leyes de propiedad intelectual locales.
- Las letras se obtienen de LRCLIB, una base de datos comunitaria y abierta. VortexSync no almacena ni redistribuye letras por su cuenta; únicamente las solicita y las cachea localmente para su visualización.
- `yt-dlp`, `ffmpeg` y `mpv` son proyectos independientes con sus propias licencias; esta aplicación solo los invoca como herramientas externas.
- El software se ofrece «tal cual», sin garantías. Consulta `Cargo.toml` para la licencia del código (MIT).
