# YAPTracker

Tracker de póker (Yet Another Poker Tracker) para Windows. Casi todo el código lo escribe una
IA y nadie lo revisa línea a línea: las pruebas y las comprobaciones de abajo son la red.
Prioridad absoluta: rapidez y fluidez de la importación, las estadísticas y el HUD. Que algo
sea difícil de hacer no es motivo para evitarlo.

- **`STATUS.md`**: qué hay hecho, qué falta y problemas abiertos. Leerlo al empezar y
  actualizarlo al terminar cada bloque de trabajo.
- **`docs/arquitectura.md`**: cómo funciona cada parte, por qué es así y cifras de referencia.
  Leer el apartado de lo que se vaya a tocar.
- **`docs/formatos-salas.md`**: cómo escriben las manos PokerStars, Winamax y GGPoker (esta, sin
  lector).
- **`docs/auditoria.md`**: para las salas. Lo que afirma tiene que seguir siendo verdad.
- **`README.md`**: para humanos. Cambiarlo solo si cambia el uso o la visión general.

Código, comentarios y documentación en español; identificadores en inglés.

## Privacidad: el repositorio es público

- **Nada personal, de nadie:** ni historiales, bases, nicks, ganancias, capturas, rutas de un
  ordenador concreto o correos; tampoco en la documentación ni en los mensajes de commit.
- **Las manos de los tests se inventan enteras.** Cambiar los nicks de una real no basta: la
  fecha, la mesa y las cartas la identifican. Fechas redondas, mesas «Uno», «Dos», «Ejemplo».
- Los historiales de quien lo usa son **solo lectura**.
- Lo propio de cada uno (rutas, notas, cosas que le pide a su IA) va en `CLAUDE.local.md` o
  `privado/`, que git ignora.

## Órdenes

```sh
cargo build --release
cargo test
cargo clippy --all-targets && cargo fmt
./target/release/yap import RUTA...   # carpetas, .txt o la copia .zip de PokerTracker 4
./target/release/yap check  RUTA...   # busca errores de lectura, sin importar
./target/release/yap bench
./target/release/yap feed --speed 30 ORIGEN DESTINO   # escribe historiales mano a mano
./target/release/yap --db OTRA watch DESTINO          # importa en directo y mide el retraso
powershell -ExecutionPolicy Bypass -File tools/installer.ps1   # el instalable
```

Si `cargo` no está en el PATH: `~/.cargo/bin`. Dónde suele haber historiales:
`%LOCALAPPDATA%\PokerTracker 4\Processed`, `Documentos\888poker*\HandHistory` y lo que busca
`rooms::detect`.

## Estructura

- `crates/yap-core`: el motor, sin interfaz. `unsafe` prohibido.
  - `parse/`: un lector por sala (`pacific` = 888, `party`, `stars`, `winamax`). Producen un
    `hand::Hand`.
  - `pt4.rs`: saca el texto de las manos de una copia de seguridad de PokerTracker 4.
  - `hand.rs`: modelo común y contabilidad del bote.
  - `analyze.rs`: mano -> una fila por jugador. **Aquí se define cada estadística.**
  - `stats.rs`: catálogo de estadísticas; cada una es un bit.
  - `store.rs`: base de datos en columnas (segmentos en disco, columnas en memoria).
    `store/old.rs`: convertir los del formato anterior.
  - `import.rs`: archivos -> manos -> segmento, leyendo solo lo nuevo y sin bloquear la base.
  - `watch.rs`: vigilar carpetas para la importación en directo.
  - `query.rs`: filtros y agregados.
  - `hud.rs`: qué enseña el HUD y con qué color (solo el contenido; lo pintan la página y
    `yap-hud`). `ranges.rs`: rangos guardados.
  - `equity.rs`, `hits.rs`: calculadora (equity y lo que liga un rango en la mesa). `eval.rs`,
    `preflop.rs`, `ev.rs`: evaluador de manos, tabla preflop y EV de los all-in.
  - `check.rs`: comprobaciones sobre historiales reales.
  - `local/huds.json` (opcional, fuera de git): HUD de serie propios de quien compila. Los lee
    `build.rs`; en el instalable no entran.
- `crates/yap-cli`: la orden `yap`.
- `crates/yap-hud`: HUD de mesa (Direct2D) y la mesa simulada `yap-sim`. El único crate con
  `unsafe`, porque la API de Windows lo exige; cada bloque con su `SAFETY:`.
- `crates/yap-app`: la aplicación (Tauri), `yaptracker.exe`.
  - `src/`: `commands.rs` (lo que puede pedir la página), `dto.rs` (los datos que viajan),
    `state.rs` (base abierta, selección actual y notas de jugador), `places.rs` (dónde se abre
    cada ventana), `rooms.rs` (salas con su carpeta: «Mientras juegas»), `live.rs` (vigilarlas)
    y `tables.rs` (qué mesa es cada ventana). Los cálculos van en `yap-core`.
  - `ui/`: HTML, CSS y módulos JavaScript sin bibliotecas ni empaquetador. Van dentro del
    `.exe`: cambiar algo obliga a recompilar.
  - `installer/hooks.nsh`: retoques al instalador de Tauri.
- `tools/`: el instalable y guiones de Node y PowerShell para probar la aplicación real.

## Probar la interfaz

Cerrarla antes de compilar (si no, el `.exe` está bloqueado). Para conducirla y hacer fotos:

```sh
WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-port=9333" ./target/release/yaptracker.exe
node tools/drive.mjs size:1440x900 "js:document.title" wait:300 shot:foto.png
PAGE=equity node tools/drive.mjs …   # una calculadora (PAGE=replayer: un reproductor)
N=1 PAGE=equity node tools/drive.mjs …   # la segunda, si hay varias ventanas de ese tipo
node tools/frames.mjs   # tras tocar el reproductor
```

HUD de mesa, sin salas: la aplicación con `--db`, una carpeta puesta como la de una sala en
«Mientras juegas», y `yap-sim --speed 10 --top ORIGEN CARPETA`. Fotos: `powershell -File
tools/winshot.ps1 "NOMBRE DE LA MESA" foto.png -Screen`; mover: `tools/winmove.ps1 "NOMBRE" x y
ancho alto`. Lanzar `yap-sim` con `Start-Process` (desde la terminal de Bash muere al acabar la
orden).

**No probar nunca sobre la base de quien lo usa:** `--db` con una carpeta temporal. Si además
tiene la suya abierta, la de prueba no arranca con el puerto (comparten la carpeta de WebView2):
darle otra con `WEBVIEW2_USER_DATA_FOLDER`, que también aparta sus preferencias. Con `--db` no
se comprueba si ya hay otra abierta.

Una base de otro `FORMAT` se aparta a `formato-N` y se reimporta sola al abrirla; la del 4 se
convierte sin reimportar (`store/old.rs`).

Tras matarla a la fuerza, WebView2 puede tardar casi un minuto en cerrarse; mientras tanto,
abrirla sin el puerto falla («recurso en uso»).

Las fotos llevan nicks de terceros: fuera del repositorio. Mirar siempre los dos temas.

## Reglas que no hay que romper

- `Action::amount` es lo que se **añade**, no el total de la calle. Importes en céntimos (cash)
  o fichas (torneo).
- Los bits de `Stat` están en disco. Las nuevas, al final. Si cambia el significado de una o las
  columnas, subir `store::FORMAT` y reimportar.
- Las filas en memoria van ordenadas por jugador. De ahí sale la velocidad: las consultas deben
  recorrer tramos seguidos (`Db::rows_of`, dos por jugador: principal y reciente) sin saltar a
  `Db::hands`. Los números de fila cambian al entrar manos (`Db::version`): no guardarlos de una
  consulta a otra sin comprobarla.
- Los nicks los escriben otros: en la página, siempre como texto (`dom.js`), nunca como HTML.
- Ningún error de lectura se calla: una mano que no cuadra se descarta y se cuenta.
- Tras tocar un lector o `analyze.rs`: `cargo test`, y `yap check` y `yap stats` sobre
  historiales propios antes y después del cambio: solo puede variar lo que se quería variar. Si
  se toca el rendimiento, `yap bench` antes y después.

## Límites del HUD

Nada de leer la memoria del cliente de póker, inyectar código, capturar su tráfico ni
automatizar jugadas: es motivo de cierre de cuenta. Solo historiales y título y posición de las
ventanas. Tampoco consejos de juego en la mesa ni compartir manos entre usuarios. El programa no
se conecta a internet. Si algo de esto cambiara, hay que cambiar antes `docs/auditoria.md`.

## Publicar una versión

1. Cambiar `version` en `Cargo.toml` (la única) y compilar, para que cambie `Cargo.lock`.
2. `cargo test`, probar el instalable de `tools/installer.ps1` y subir el commit.
3. Etiqueta `v` + versión (`v0.1.0`): GitHub compila el instalable (`.github/workflows/publicar.yml`)
   y lo deja en un borrador de «Releases», que publica una persona.
