# Cómo funciona por dentro y por qué

Para quien vaya a tocar el código. La estructura de carpetas y las reglas están en
[CLAUDE.md](../CLAUDE.md); aquí, el porqué de las cosas.

## Decisiones de fondo

- **Rust.** Rendimiento de C++, y el compilador impide errores de memoria, que aquí importa más
  de lo normal porque nadie revisa el código a mano.
- **Base de datos propia en columnas, no SQLite ni PostgreSQL.** Con los mismos datos, las
  estadísticas de todos los jugadores costaban 659 ms en SQLite.
- **Una estadística = un bit de oportunidad y otro de acción.** No se guardan porcentajes ya
  calculados. Sumarlo todo cuesta milisegundos, así que cambiar el HUD o un filtro nunca obliga a
  recalcular la base.
- **Filas ordenadas por jugador en memoria** y, dentro de cada uno, por fecha. Lo primero pasó la
  consulta principal de 41 a 4,5 ms; lo segundo da la gráfica sin ordenar nada.
- **El texto original se guarda comprimido.** Permite el reproductor, y reconstruirlo todo aunque
  la sala borre los historiales.
- **Interfaz con Tauri, sin bibliotecas de JavaScript.** Todo el cálculo está en Rust; la página
  solo pinta. La gráfica es un lienzo propio y las listas solo crean las filas que se ven.
- **HUD nativo (Direct2D), dentro del mismo programa.** Comparte la base en memoria y la
  importación en directo. La ventana web se puede cerrar al jugar.

## Leer manos

- Cada lector comprueba que las cuentas del bote cuadran. Si no, la mano se descarta y se cuenta.
  En PokerStars y Winamax, que escriben su comisión, tiene que salir al céntimo
  (`Hand::finish_with_rake`).
- **Quien se retira antes de repartir no juega la mano.** 888 lo escribe así cuando está ausente;
  contarlo descolocaba las posiciones de los demás.
- **888** añade cada mano al final del archivo de su mesa en cuanto acaba, seguida de cuatro
  saltos de línea. Puede haber dos mesas distintas con el mismo nombre el mismo día.
- **partypoker con asientos ocultos** (`Player1`…): los nombres se deducen por el orden de acción;
  el que no se puede deducir queda como anónimo. A veces entrega el número de la mano pero no la
  mano («not available here»).
- **El dinero de los torneos va aparte.** Sus importes son fichas: por defecto se ve solo cash y
  nunca se suman. Un freeroll de partypoker no lleva «Buy-in» y se reconoce por `Trny:`.
- **«Cash out» de PokerStars:** el resultado es lo que pagó la sala (`Seat::cashed`); para WWSF y
  W$SD cuenta quién ganó el bote. **Dinero que pone la sala** (Winamax Escape): `Hand::bonus`.
- **Copias de PokerTracker 4:** se leen del `.zip`, no de su PostgreSQL. No hace falta su
  contraseña ni que esté instalado. Solo se aprovecha el texto de las manos. Su «Export Hands»
  también se lee.

## Estadísticas

Se definen en `analyze.rs` y se han comparado fila a fila con las que guarda PokerTracker 4, en
más de dos millones. VPIP, PFR, 3-bet, 4-bet, c-bets, check-raise, donk y WWSF salen idénticas.
Distintas a propósito:

- **RFI:** PokerTracker cuenta a la ciega grande cuando solo quedan ciegas de entrada que han
  pasado. Aquí no: puede pasar gratis, no es una apertura.
- **Squeeze:** PokerTracker da oportunidad a quien no tiene fichas para subir, y cuenta como
  squeeze algunas 4-bets de quien antes solo igualó.

**EV all-in** (`ev.rs`): equity exacta, con botes laterales, desde que nadie más puede decidir. Las
cartas enseñadas por quien se retiró no se quitan de la baraja, y la parte muerta de una ciega no
cuenta para cerrar la acción: las dos cosas, como PokerTracker. La tabla preflop de dos manos
(`preflop.bin`) se rehace con `yap preflop-table`. Los all-in preflop de tres o más se cuentan por
combinaciones de rangos (`eval::preflop_by_ranks`), no mesa a mesa.

## La base de datos

- **En disco**, segmentos que no se modifican: `NNNNNN.seg` (columnas) y `NNNNNN.raw` (texto, zstd
  1). El `.seg` toma su nombre definitivo al final, así que un corte no deja nada a medias. Los
  pequeños se juntan de 4 en 4 (`Db::plan_merge`), y el nuevo dice a cuáles sustituye.
- **En memoria**, dos zonas ordenadas por jugador: la principal y la de filas recientes. Añadir solo
  reordena la segunda; al pasar de 131.072 filas se juntan.
- **Máscaras de 128 bits** partidas en dos columnas de 64. Solo un 5 % de las filas tiene algo en la
  mitad alta; se marcan (`KIND_HIGH_STATS`) y las demás no la leen.
- **Abrir:** cada segmento guarda sus filas ya ordenadas y cada columna se lee directamente en su
  sitio, en trozos y en todos los núcleos. La suma de verificación se hace con cada trozo.
- **Guardar sin bloquear:** `Db::stage` (leyendo), `Staged::write` (sin cerrojo) y `Db::commit` (el
  único que bloquea, y es rápido).
- **Filtros:** las condiciones se deciden una vez por tramo (`Filter::each`), no por fila. «Contra un
  rival» busca primero las manos que cumplen (`query::hands_where`) y filtra con ese conjunto.

## Importación en directo

Con «Mientras juegas» encendido se vigilan solo las carpetas de las salas marcadas. Las demás se
leen al pulsar «Buscar manos nuevas». De 25 a 45 ms desde que la sala escribe hasta que la mano está
en la base.

- **Solo se lee lo nuevo** (`import::Source`): de cada archivo se guarda hasta dónde se leyó y una
  huella de su principio y de lo de justo antes. Si no cuadra, se relee entero.
- **Una mano a medias se espera:** la última de un archivo solo entra si se lee bien y la sigue un
  salto de línea.
- **PokerTracker 4 a la vez:** mueve los archivos tal cual a `Processed`. Uno nuevo con el nombre de
  otro ya leído sigue desde donde se quedó.
- **Avisos de Windows y sondeo:** además de los avisos, cada 500 ms se mira el tamaño de los archivos
  recientes, y cada 5 minutos se repasan las carpetas.

## HUD

- **Qué se enseña** lo decide `yap_core::hud`: celdas, texto, color y muestra pequeña. La página y
  `yap-hud` pintan lo mismo. Siempre oscuro, porque va encima de las mesas.
- **Qué mesa es cada ventana** (`tables.rs`): la que tiene en el título, como palabras enteras, el
  nombre de una mesa con manos en las últimas dos horas. Con nombres repetidos, deciden las ciegas
  del título y luego la mano más reciente. Quién se sienta dónde sale de la última mano del archivo.
- **Mesas rápidas** (Snap, Zoom, Go Fast): sin HUD. Los rivales cambian en cada mano y el historial
  llega al acabarla.
- **La capa** (`yap-hud`): una ventana sin marco por mesa, transparente por píxel, propiedad de la
  mesa y justo encima de ella en el orden de ventanas. Sigue los movimientos con `SetWinEventHook`.
  Se pinta con Direct2D en un mapa de bits (`UpdateLayeredWindow`), con la escala de la pantalla de la
  mesa y las letras ajustadas a los píxeles.
- **Asientos** (`hud::ring`): en el orden de la mesa, con el usuario abajo. 888 numera los de 6 como si
  fueran de 10 (1, 2, 4, 6, 7 y 9).
- **Dónde va cada panel** lo guarda cada HUD (`Layout::places`, en % de la mesa). Lo que se arrastra en
  una mesa abierta dura hasta cerrarla.
- **Los reproductores en ventana** usan la misma capa (`hud_layer`), para que los paneles puedan salirse.
- **Las notas** se abren en una ventana suelta, creada en otro hilo para no parar el HUD y sin ser
  propiedad de la mesa: eso juntaría las colas de mensajes de los dos programas.

## La aplicación

- **Ventanas aparte:** cada mano se abre en la suya. Qué mano enseña cada una lo sabe Rust
  (`App::windows`). `places.rs` recuerda dónde estaba la última de cada tipo.
- La calculadora tiene de dueña la ventana que la abre: queda encima de YAPTracker, no de los demás
  programas.
- En Tauri, crear una ventana desde una orden síncrona la deja en blanco en Windows: hacerlo en una
  asíncrona. El `listen` general oye los avisos dirigidos a cualquier ventana: cada una escucha con el
  suyo (`store.on`).
- **Junto al reloj:** con la importación en directo encendida, cerrar la ventana deja el motor y el HUD
  y destruye la ventana web, que es lo que más memoria usa.
- **Dónde está la base** (`data_dir`): `--db`; si no, `data/` del proyecto cuando el `.exe` está dentro
  de él; si no, `%LOCALAPPDATA%\YAPTracker`. Por eso el instalador no usa esa carpeta, que es la que
  elegiría Tauri, sino `%LOCALAPPDATA%\Programs\YAPTracker`.
- **`target-cpu=x86-64-v3`** (`.cargo/config.toml`): el evaluador va casi el doble de rápido, a cambio
  de no abrirse en procesadores anteriores a 2015.

## Calculadora de equity

Un rango es un peso de 0 a 1 para cada una de las 1.326 manos. Según el caso (`equity.rs`):

- Manos concretas: exacto.
- Dos rangos antes del flop: exacto, con la tabla.
- Dos rangos con flop o turn: exacto. Por cada mesa completa se evalúa cada mano una vez y se recorren las
  dos listas ordenadas con los pesos acumulados, quitando las que comparten carta.
- Varios rangos: exacto si hay pocas combinaciones; si no, repartos al azar durante 250 ms en todos los
  núcleos (±0,02 % con tres jugadores).

`hits.rs` clasifica lo que liga un rango con la mesa y solo cuenta lo que aportan sus cartas. Los textos de
rangos admiten pesos (`AKo:0.5`, `[50]AKo, KQs[/50]`).

## Cifras de referencia

Con unas 600.000 manos, 2,8 millones de filas y 12.000 jugadores, en un portátil con un Ryzen 7 5700U. Para
saber si un cambio empeora algo, medir antes y después en el mismo ordenador con `yap bench`.

| | |
|---|---|
| Importar desde cero | 6,3 s |
| Abrir la base | 75 ms (175 con dos segmentos grandes) |
| Todas las estadísticas de todos los jugadores | 11 ms |
| Lo mismo con filtros | 6 ms |
| Totales de un jugador con casi todas las manos | 2,2 ms |
| Su gráfica | 3,6 ms |
| Una mesa de HUD con 6 rivales frecuentes | 1,8 ms |
| Tamaño en disco, con el texto original | 298 MB |
| Del clic en un filtro a la pantalla pintada | unos 50 ms |
| Memoria: programa + WebView2 | 238 MB + unos 420 MB |
