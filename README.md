<p align="center">
  <img src="docs/img/logo.png" alt="Un duende con chistera y el as de tréboles en la mano" width="200">
</p>

<h1 align="center">YAPTracker</h1>

<p align="center"><em>Yet Another Poker Tracker</em></p>

Sí... otra herramienta para el trackeo y el estudio del póker. Porque al mundo le faltaba una
más.

Lee los historiales que tu sala guarda en el ordenador, saca las estadísticas tuyas y de tus
rivales, y te las enseña en la mesa y en casa, cuando toca averiguar si fue mala suerte o
fuiste tú. (Fuiste tú. Pero ahora con gráficas.)

Es gratis, es rápido y todo se queda en tu ordenador. El duende no garantiza ganancias: solo
te mira así mientras pagas el river.

## Qué hace

- **Importa** historiales de **888poker**, **partypoker**, **PokerStars** y **Winamax** (Hold'em
  sin límite, cash y torneos) y copias de seguridad de **PokerTracker 4**.
- **Resumen:** gráfica de ganancias con y sin showdown, EV de los all-in (la línea de «yo iba
  ganando») y desglose por mes, límite, posición, jugadores en la mesa y cartas.
- **66 estadísticas**, de VPIP, PFR y 3-bet a lo que haces en cada calle, con filtros por
  fecha, sala, límite, posición, jugada y rival.
- **Reproductor de manos:** paso a paso, para volver a sufrirlas desde otro ángulo. Cada una en
  su ventana si quieres varias.
- **Rivales:** sus números y tus notas sobre ellos.
- **Calculadora de equity:** manos o rangos de hasta 6 jugadores, qué liga un rango con la mesa
  y cómo cambia todo con la carta siguiente.
- **En directo y HUD:** cada mano entra en centésimas de segundo y, encima de la mesa, un panel
  por jugador que colocas y configuras a tu gusto. En las mesas rápidas (Snap, Zoom, Go Fast)
  no sale.

Va rápido de verdad: 600.000 manos se importan en unos 6 segundos, y todas las estadísticas de
12.000 jugadores salen en unas 12 milésimas.

> **Versión 0.1.** El HUD está probado con mesas simuladas, todavía no con una sala real, y los
> lectores de PokerStars y Winamax han visto pocas manos. Lo que falta está en
> [STATUS.md](STATUS.md).

## Instalarlo

1. Descarga `YAPTracker_…_x64-setup.exe` de [Releases](../../releases/latest) y ábrelo. No pide
   permisos de administrador.
2. Windows avisará de que «protegió su PC»: el instalador no está firmado (firmar cuesta dinero
   y el duende no suelta la olla). «Más información» → «Ejecutar de todas formas». Si no te
   fías, haces bien: compílalo tú, más abajo.
3. En «Importar», arrastra tu carpeta de historiales o tu copia de PokerTracker 4. Para jugar
   con HUD, marca tu sala en «Mientras juegas» y enciéndelo.

Hace falta Windows 10 u 11 de 64 bits y un procesador de 2015 o posterior. En PokerStars hay
que activar antes que guarde las manos, en inglés.

Tus historiales no se tocan. La base vive en `%LOCALAPPDATA%\YAPTracker` y desinstalar no la
borra, salvo que marques la casilla de eliminar los datos.

## Antes de usar el HUD

Cada sala tiene sus normas sobre programas externos, y cambian. Comprueba las de la tuya:
**la cuenta es tuya, no nuestra**. Algunas prohíben también las calculadoras de equity con su
programa abierto.

YAPTracker solo lee los historiales y el título y la posición de las ventanas. No mira la
memoria de la sala, no pulsa botones, no aconseja jugadas y no se conecta a internet. Si eres
de una sala y quieres comprobarlo: **[docs/auditoria.md](docs/auditoria.md)**.

## Por dentro

Rust, con una interfaz de HTML y JavaScript sin bibliotecas (Tauri) y un HUD nativo de Windows.

```
historiales ──> lector de cada sala ──> análisis ──> base de datos ──> ventana y HUD
  (texto)        (888, PokerStars…)    (decisiones)    (columnas)
```

La idea que lo sostiene todo: por cada jugador, mano y estadística se guardan dos bits, «pudo
hacerlo» y «lo hizo». Cualquier porcentaje, con cualquier filtro, es contar bits.

| Dónde | Qué |
|---|---|
| `crates/yap-core` | El motor: lectores, estadísticas, base de datos, equity |
| `crates/yap-app` | La aplicación, con la interfaz en `ui/` |
| `crates/yap-hud` | El HUD, y `yap-sim`, una mesa de mentira para probarlo |
| `crates/yap-cli` | `yap`, lo mismo desde la terminal |

## Seguir con él

Clona el repositorio e instala [Rust](https://rustup.rs) (con las herramientas de C++ de Visual
Studio que pide). Desde la carpeta:

```powershell
cargo test
cargo build --release
.\target\release\yaptracker.exe
```

El programa compilado guarda su base en `data\`, dentro del proyecto y fuera de git. Para hacer
el instalable (necesita además [Node](https://nodejs.org)):

```powershell
powershell -ExecutionPolicy Bypass -File tools/installer.ps1
```

**¿Con una IA?** Así se ha escrito casi todo. Abre la carpeta con la tuya y dile qué quieres:
las reglas de la casa están en [CLAUDE.md](CLAUDE.md) (o `AGENTS.md`, que lleva al mismo sitio).
**¿A mano?** Empieza por lo mismo:

- [CLAUDE.md](CLAUDE.md): estructura, órdenes y reglas que no hay que romper.
- [STATUS.md](STATUS.md): qué está hecho, qué falta y qué falla.
- [docs/arquitectura.md](docs/arquitectura.md): cómo funciona cada parte y por qué es así.
- [docs/formatos-salas.md](docs/formatos-salas.md): cómo escribe las manos cada sala.

Una norma por encima de las demás: **ni una mano real ni un nick de nadie en el repositorio**.

## Licencia

[MIT](LICENSE): haz con él lo que quieras, sin garantías. No tiene relación con ninguna sala ni
con los demás programas que se mencionan. Juega con cabeza.
