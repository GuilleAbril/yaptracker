# Estado

Versión 0.1.0. Última actualización: 2026-12-18.

Qué hay hecho, qué falta y qué falla. El porqué de las cosas está en
[docs/arquitectura.md](docs/arquitectura.md). Este archivo es público: sin datos personales.

## Hecho

| Parte | Cómo está |
|---|---|
| Lectores de 888poker y partypoker | Probados con cientos de miles de manos |
| Lectores de PokerStars y Winamax | Probados con algo más de mil manos. Faltan más, sobre todo recientes |
| Copias de seguridad de PokerTracker 4 | Hecho; estadísticas comparadas con las suyas |
| Resumen, gráfica, filtros, manos, reproductor, rivales, notas | Hecho |
| EV all-in y calculadora de equity | Hecho |
| HUD personalizables, con editor | Hecho. De serie viene el básico |
| Importación en directo | Hecho, medida con historiales escritos mano a mano (`yap feed`) |
| HUD sobre las mesas | Hecho sobre mesas simuladas (`yap-sim`) |
| Instalable para Windows | Hecho, sin firmar |

## Falta

- **Probar el HUD con una sala real**, empezando por dinero de juego y con el permiso de la sala: el
  título de sus ventanas, dónde pinta los asientos y que los avisos de Windows lleguen igual con la
  sala escribiendo. Los títulos de los torneos (`tables::title_name`) son una suposición.
- **HUD en una segunda pantalla** con otra escala: hecho, sin probar.
- **HUD en mesas rápidas** (Snap, Zoom, Go Fast): no hay. Los rivales cambian en cada mano y el
  historial llega tarde. Además, hay que saber si cada sala lo permite.
- **GGPoker y CoinPoker**, para importar después de jugar: saldrían casi enteros del lector de
  PokerStars (ver `docs/formatos-salas.md`).
- **Resúmenes de torneo** (puesto y premio): no se leen.
- Solo se admite Hold'em sin límite.

## Problemas abiertos

- **partypoker con asientos ocultos:** los nombres se deducen por el orden de acción. Si falta una
  línea y las cuentas cuadran, podría quedar alguno cambiado.
- **partypoker en directo:** no se sabe si escribe cada mano de una vez. Si la escribiera a trozos, una
  mano cortada justo antes de un cobro podría leerse como buena.
- **Dos mesas con el título idéntico** y las mismas ciegas enseñarían el mismo HUD.
- La capa del HUD es propiedad de la ventana de la sala, lo que junta sus colas de mensajes: si la sala
  se cuelga, podría notarse en el HUD.
- Al arrastrar de golpe la barra de una lista muy larga, las filas salen vacías un instante.
- Con una mesa del reproductor de menos de 560 px, los HUD grandes no caben: sale el del jugador por el
  que pasa el ratón.
- Los flujos de GitHub (`.github/workflows`) no se han ejecutado todavía.
