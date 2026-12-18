# Cómo guardan las manos otras salas

Investigación del 2026-12-18 para importar PokerStars y Winamax, con GGPoker y otras de
propina. **PokerStars y Winamax ya tienen lector** (`parse/stars.rs` y `parse/winamax.rs`);
las demás, no.

Sale de las guías de PokerTracker 4, Hold'em Manager y Hand2Note y de las páginas de las
salas (enlaces al final). Antes de dar un lector por bueno hay que pasarle `yap check` con
historiales reales propios.

Los ejemplos están inventados: nicks, números, mesas y cartas. Los tres primeros son **la
misma mano** escrita por cada sala, para ver en qué se diferencian.

## Resumen

| | PokerStars | Winamax | GGPoker |
|---|---|---|---|
| ¿Guarda las manos en el ordenador? | Sí, si se activa | Sí, siempre | No: se descargan |
| ¿Importar en directo y HUD? | Sí | Sí | No, prohibido desde octubre de 2026 |
| ¿Nicks de los rivales? | Sí | Sí, salvo mesas con nicks ocultos | No, códigos |
| Parecido a lo que ya se lee | Mucho a 888 | Medio | Casi igual a PokerStars |
| Dificultad principal | Muchas variantes según el año | El bote y las ciegas muertas | Poca, una vez hecho PokerStars |

Lo siguiente, si interesa repasar manos propias, sería GGPoker. CoinPoker es también de la familia de PokerStars.

## PokerStars

### Dónde están

- `%LOCALAPPDATA%\PokerStars.ES\HandHistory\<nick>\`. Un foro dice que las instalaciones
  nuevas usan `PokerStars.Spain`: buscar todas las que empiecen por `PokerStars`.
- El usuario tiene que activarlo: *Settings > Playing History > Hand History > Save My Hand
  History*, y ahí mismo **Save in English**. Igual en *Tournament Summaries* (carpeta
  `TournSummary`).
- Si no estaba activado, se pueden pedir por correo desde el programa: *Tools > History &
  Stats > Get Hand History*.
- Desde mayo de 2025 solo guarda las manos en las que te reparten cartas.

### Una mano

```text
PokerStars Hand #999000000001:  Hold'em No Limit (€0.05/€0.10 EUR) - 2026/12/01 21:30:15 CET [2026/12/01 15:30:15 ET]
Table 'Ejemplo IV' 6-max Seat #3 is the button
Seat 1: Ana_R (€10 in chips) 
Seat 2: pez dorado (€8.40 in chips) 
Seat 3: Heroe (€12.35 in chips) 
Seat 4: Beto77 (€10 in chips) 
Seat 5: Kiko (€5.20 in chips) is sitting out
Seat 6: Luz (€10.15 in chips) 
Beto77: posts small blind €0.05
Luz: posts big blind €0.10
*** HOLE CARDS ***
Dealt to Heroe [Ah Kd]
Ana_R: folds 
pez dorado: raises €0.20 to €0.30
Heroe: raises €0.60 to €0.90
Beto77: folds 
Luz: folds 
pez dorado: calls €0.60
*** FLOP *** [Kc 7d 2s]
pez dorado: checks 
Heroe: bets €1.20
pez dorado: calls €1.20
*** TURN *** [Kc 7d 2s] [9h]
pez dorado: checks 
Heroe: bets €3
pez dorado: folds 
Uncalled bet (€3) returned to Heroe
Heroe collected €4.14 from pot
Heroe: doesn't show hand 
*** SUMMARY ***
Total pot €4.35 | Rake €0.21 
Board [Kc 7d 2s 9h]
Seat 1: Ana_R folded before Flop (didn't bet)
Seat 2: pez dorado folded on the Turn
Seat 3: Heroe (button) collected (€4.14)
Seat 4: Beto77 (small blind) folded before Flop
Seat 6: Luz (big blind) folded before Flop
```

Las manos van separadas por líneas en blanco, la más antigua primero.

**La cuenta:** `Total pot` = lo puesto menos lo devuelto = cobrado + `Rake`.

### Cabecera

- Empieza por `PokerStars Hand #`, `PokerStars Game #` (antiguas), `PokerStars Zoom Hand #`
  o `Betfair Hand #` (PokerStars dentro de Betfair, 2026).
- Detrás de los dos puntos, uno o dos espacios. A veces falta la moneda: `(€0.02/€0.05)`.
- Con tope: `($0.05/$0.10 - $3 Cap -  USD)`. En Italia añade `[AAMS ID: …]`.
- Fecha: la primera es la local y la de los corchetes, la de Nueva York. Puede venir solo
  `ET`, la hora con una cifra (`7:59:19`) y en 2008 `2008/09/03 - 21:14:06 (ET)`.
- El `€` puede estar en UTF-8 o en cp1252, y el archivo puede empezar por un BOM.
- Torneo: `PokerStars Hand #…: Tournament #999000301, €4.50+€0.50 EUR Hold'em No Limit -
  Level I (25/50) - fecha`. Con recompensas son tres partes (`€4.50+€4.50+€1.00`); también
  `Freeroll`. Mesa: `Table '999000301 1' 6-max Seat #1 is the button`.

### Líneas

| Línea | Qué hacer |
|---|---|
| `nick: posts small blind / big blind €X` | Un segundo `big blind` es de quien entra |
| `nick: posts small & big blinds €0.15` | Las dos a la vez: la pequeña es muerta |
| `nick: posts the ante 85` | Puede pagarla un ausente, que luego aparece retirándose |
| `nick: posts straddle €X`, `posts button blind €X` | Ciega voluntaria o especial |
| `nick: calls €X`, `bets €X` | X es lo añadido |
| `nick: raises €X to €Y` | Añadido = Y − lo que ya había puesto en esa calle |
| `… and is all-in`, `… and has reached the €10 cap` | Sufijos |
| `nick: folds [Ah Qd]` | Enseña cartas al retirarse |
| `Uncalled bet (€X) returned to nick` | Devolución. En 2011 a veces falta |
| `nick collected €X from pot / main pot / side pot / side pot-1` | **Sin** dos puntos |
| `nick: shows [Ah Kd] (…)`, `mucks hand` | Las del que no enseña, en el resumen: `mucked [9s Ah]` |
| `nick cashed out the hand for €X \| Cash Out Fee €Y` | Trato aparte con la sala: no toca el bote. Si quien vende gana, no hay `collected`: lo dice el resumen, `won (€X) … (pot not awarded as player cashed out)` |
| `Total pot €19.84 Main pot €5.37. Side pot-1 €7.50. … \| Rake €0.89` | Solo valen el primero y la comisión |
| `nick finished the tournament in 8th place [and received €X]` | Puesto en el torneo |
| `nick wins €X for eliminating …`, `wins the €X bounty for …` | Recompensas |
| `nick said, "…"`, `has timed out`, `joins`, `leaves`, `sits out`, `is disconnected` | Nada |
| `Hand cancelled` | Mano anulada |

### Trampas

1. **Nicks** con espacios, dos puntos, corchetes o paréntesis: buscar siempre entre los
   nicks sentados, y el más largo que encaje, como ya hace `Hand::actor`.
2. **Dos repartos:** `*** FIRST TURN ***`, `*** SECOND RIVER ***`, `*** FIRST SHOW DOWN
   ***`, `FIRST Board […]`. Los cobros de los dos se suman.
3. **Carta que falta:** a veces `*** TURN *** [Kc 7d 2s] []`. Está en `Board […]`.
4. **Subida sobre una ciega incompleta:** si el ciego grande tiene 35 fichas de 50, los
   demás igualan 50 y la subida se cuenta desde 50.
5. Espacios sueltos al final de las líneas (ya los quita `Lines`).
6. El formato de *archivo* (lo que llega por correo) separa con `*********** # 1
   **************` y puede llevar un espacio delante de cada línea.
7. **Split Hold'em**, 6+, Fusion y Omaha van por la misma cabecera: descartarlas contándolas.

### Resumen de torneo

```text
PokerStars Tournament #999000301, No Limit Hold'em
Buy-In: €4.50/€0.50 EUR
9 players
Total Prize Pool: €40.50 EUR
Tournament started 2026/12/01 20:00:00 CET [2026/12/01 14:00:00 ET]

  1: Ana_R (Spain), €20.25 (50%)
  2: Heroe (Spain), €12.15 (30%)
…
You finished in 2nd place
```

Las reentradas salen como `nick [2]`, y quien sigue jugando, como `still playing`.

### Normas

PokerStars publica una lista de programas permitidos, con PokerTracker 4 en ella. Las
estadísticas solo pueden salir de manos propias, y el HUD no puede cambiar solo según la
situación. Las calculadoras de equity, ICM o GTO están prohibidas con el programa abierto:
**nuestra calculadora también**.

## Winamax

### Dónde están

- Programa actual: `%APPDATA%\winamax\documents\accounts\<nick>\history\`.
- Antiguos: `Documents\Winamax Poker\accounts\<nick>\history\` y, dentro de `%APPDATA%`,
  `wam.04351C…\Local Store\documents\accounts\…` (Francia) o `wames.0435…` (España).
- No hay que activar nada: la carpeta aparece tras la primera mano. La ruta se ve en
  *Options > General*.
- PokerTracker y Hold'em Manager piden el programa en inglés. Todas las muestras lo están.
- Un archivo por mesa o torneo, `20261201_Ejemplo_real_holdem_no-limit.txt`. Los torneos
  tienen otro terminado en `_summary.txt`, sin manos.

### La misma mano

```text
Winamax Poker - CashGame - HandId: #99900001-12-1796157015 - Holdem no limit (0.05€/0.10€) - 2026/12/01 20:30:15 UTC
Table: 'Ejemplo' 6-max (real money) Seat #3 is the button
Seat 1: Ana_R (10€)
Seat 2: pez dorado (8.40€)
Seat 3: Heroe (12.35€)
Seat 4: Beto77 (10€)
Seat 5: Kiko (5.20€)
Seat 6: Luz (10.15€)
*** ANTE/BLINDS ***
Beto77 posts small blind 0.05€
Luz posts big blind 0.10€
Dealt to Heroe [Ah Kd]
*** PRE-FLOP *** 
Ana_R folds
pez dorado raises 0.20€ to 0.30€
Heroe raises 0.60€ to 0.90€
Beto77 folds
Luz folds
pez dorado calls 0.60€
*** FLOP *** [Kc 7d 2s]
pez dorado checks
Heroe bets 1.20€
pez dorado calls 1.20€
*** TURN *** [Kc 7d 2s][9h]
pez dorado checks
Heroe bets 3€
pez dorado folds
Heroe collected 7.14€ from pot
*** SUMMARY ***
Total pot 7.14€ | Rake 0.21€
Board: [Kc 7d 2s 9h]
Seat 3: Heroe (button) won 7.14€
```

**La cuenta es otra.** No avisa de los 3 € que nadie igualó: los mete en lo cobrado
(4,14 + 3 = 7,14). Y `Total pot` ya va **sin** la comisión: `Total pot` + `Rake` = todo lo
puesto. Comprobado a mano con tres casos: una normal, una Go Fast y una Escape.
`Hand::finish` ya sabe tratar salas que cobran así.

### Cabecera

- `HandId` son tres números: mesa o torneo (**hasta 19 cifras**), mano dentro de la mesa y
  segundos desde 1970. Los dos primeros identifican la mano.
- Hora **UTC** (en muestras antiguas, CET o CEST).
- Rápidas, en el sitio de `CashGame`: `Go Fast "Ejemplo"`, `ESCAPE "…"`, `HOLD-UP "…"`.
- Torneo: `Winamax Poker - Tournament "Expresso" buyIn: 0.93€ + 0.07€ level: 1 - HandId:
  #… - Holdem no limit (10/20) - …`. Con ante son tres números, y el ante va **primero**:
  `(140/600/1200)`. La inscripción también puede ser `Ticket`, `Free` o tener tres partes.
- Mesa de torneo: `Table: 'Expresso(999000401)#0' 3-max (real money) Seat #1 is the button`.
  Asientos en fichas, `(18694)`, y con recompensa `(18694, 9€ bounty)`.

### Líneas

Como PokerStars pero **sin dos puntos** tras el nick y con `€` detrás del número.

| Línea | Qué hacer |
|---|---|
| `nick posts ante 140` | Ante |
| `nick posts big blind 0.10€ out of position` | Entra pagando la grande: cuenta en la calle |
| `nick posts small blind 0.05€ out of position` | Ciega pequeña **muerta**. Si es mayor que la grande, son las dos juntas (y detrás, `posts big blind 0€`) |
| `nick denies big blind` | No paga: nada |
| `nick collected X from pot / main pot / side pot 1` | Cobro, con lo no igualado dentro |
| `nick shows [Ah Kd] (One pair : Kings)` | Cartas |
| `Escape to Pot: total 0.10€` | Dinero que **pone la sala**: entra en el bote |
| `Total pot 24.46€ \| No rake` | Sin comisión |

### Trampas

1. **Subir tras una ciega pequeña muerta.** El «to» incluye la muerta: con 0,01 muertos,
   `raises 0.27€ to 0.37€` son 0,36 en la calle. En los `calls` no pasa.
2. **Ausentes:** salen en los asientos sin decir que no juegan (Kiko, arriba). Solo cuentan
   los que hacen algo.
3. **Botes laterales:** si el de la apuesta no igualada pierde, la recupera con un
   `collected 3€ from side pot 1` que parece un bote ganado y no lo es.
4. El tablero puede venir pegado (`[Kc 7d 2s][9h]`) o no, y con dos puntos (`*** FLOP ***:`).
5. En torneos el total puede ir abreviado (`Total pot 15.52k`): fiarse de los cobros.
6. `Incognito 1`, `Incognito 2`…: nicks ocultos. No son la misma persona de una mesa a otra.
7. En torneos de 2010 hay medias fichas (`292.50`) y las cuentas no salen: se descartan.
8. Una muestra de 2014 no cuadra ni a mano: error de la sala. Se descarta y se cuenta.

### Resumen de torneo

```text
Winamax Poker - Tournament summary : Expresso(999000401)
Player : Heroe
Buy-In : 0.93€ + 0.07€
Registered players : 3
Mode : sng
Type : sitngo
Speed : turbo
Prizepool : 3€
Tournament started 2026/12/01 20:08:30 UTC
You played 3min 28s
You finished in 1st place
You won 3€
```

### Normas y HUD

La ayuda de winamax.es permite programas de seguimiento autorizados y prohíbe las funciones
que cambian solas según la situación. Uno propio como este no está en ninguna lista:
preguntar a su soporte antes de usar el HUD. Importar después de jugar no tiene ese
problema. PokerTracker se conecta además a un puerto del programa (*Options > Tracker*)
para el HUD; no está documentado y los archivos bastan.

## GGPoker

No escribe nada en el ordenador: las manos se bajan de **PokerCraft** en un `.zip`
(últimos 90 días). Desde octubre de 2026 está prohibido cualquier programa externo con el
suyo abierto: solo sirve para importar después. No encontré prueba de que opere en España.

```text
Poker Hand #RC999000001: Hold'em No Limit ($0.05/$0.1) - 2026/12/01 21:30:15
Table 'RushAndCash990001' 6-max Seat #3 is the button
Seat 1: 1a2b3c4d ($10 in chips)
Seat 2: 5e6f7a8b ($8.4 in chips)
Seat 3: Hero ($12.35 in chips)
Seat 4: 9c0d1e2f ($10 in chips)
Seat 6: 3a4b5c6d ($10.15 in chips)
9c0d1e2f: posts small blind $0.05
3a4b5c6d: posts big blind $0.1
*** HOLE CARDS ***
Dealt to 1a2b3c4d 
Dealt to 5e6f7a8b 
Dealt to Hero [Ah Kd]
Dealt to 9c0d1e2f 
Dealt to 3a4b5c6d 
1a2b3c4d: folds
5e6f7a8b: raises $0.2 to $0.3
Hero: raises $0.6 to $0.9
9c0d1e2f: folds
3a4b5c6d: folds
5e6f7a8b: calls $0.6
*** FLOP *** [Kc 7d 2s]
5e6f7a8b: checks
Hero: bets $1.2
5e6f7a8b: calls $1.2
*** TURN *** [Kc 7d 2s] [9h]
5e6f7a8b: checks
Hero: bets $3
5e6f7a8b: folds
Uncalled bet ($3) returned to Hero
*** SHOWDOWN ***
Hero collected $4.14 from pot
*** SUMMARY ***
Total pot $4.35 | Rake $0.21 | Jackpot $0 | Bingo $0 | Fortune $0 | Tax $0
Board [Kc 7d 2s 9h]
Seat 3: Hero (button) won ($4.14)
```

Diferencias con PokerStars:

- El usuario es siempre `Hero` y los demás, un código: **sus estadísticas no valen**, solo
  las propias.
- La comisión son todos los campos tras `Total pot` (Rake, Jackpot, Bingo, Fortune, Tax),
  que faltan en manos antiguas.
- El número lleva letras según el juego: `RC` rápidas, `TM` torneo, `SG` Spin, `HD` mesas
  normales. Millares con coma: `24,940`.
- `*** SHOWDOWN ***` junto, y sale aunque nadie enseñe. Con all-in, los `shows` van en mitad
  de la mano. Un cobro puede llevar dos puntos: `Hero: collected`.
- `nick: straddle $0.1` (sin «posts»), y puede haber varios seguidos. `posts missed blind`.
- Hasta tres repartos; `SECOND Board [6c]` trae **solo las cartas nuevas**.
- `Cash Drop to Pot : total $1`: dinero de la sala, entra en el bote.
- `Chooses to EV Cashout`, `Receives Cashout ($X)`, `Pays Cashout Risk ($X)`: aparte del bote.
- En cada archivo, la mano más nueva va primero. La hora no dice su zona.
- Torneo: `Tournament #999001, Nombre, con comas Hold'em No Limit - Level10(1,000/2,000)`,
  y las nuevas con el ante dentro: `Level1(100/200(30))`.

## Otras

- **CoinPoker**: se piden desde el programa
  (*PokerIntel > Game History > Download Hands*) y llegan por correo. Familia de
  PokerStars: `CoinPoker Hand #…: NLH (₮0.01/₮0.02)`, rivales en código, y líneas propias
  como `nick: ALLIN ₮0.26`, `nick: RETURN ₮0.50` y `SPLASH dropped ₮0.40`.
- **iPoker:** XML en `%LOCALAPPDATA%\<sala>\data\<nick>\History\Data`. Lector nuevo entero.
- **Estándares abiertos:** [Open Hand History](https://hh-specs.handhistory.org/)
  (JSON, archivos `.ohh`, impulsado por PokerTracker) y
  [PHH](https://phh.readthedocs.io/) (Universidad de Toronto). Pocas salas los escriben,
  pero el primero serviría para exportar.

**PokerTracker y Hand2Note** no tienen formato secreto: leen estos mismos textos, uno por
sala, y PokerTracker exige el inglés. PokerTracker guarda el original en su carpeta
`Processed`. La API pública de Hand2Note es para convertidores y no describe las salas.

## Cómo está hecho

- `parse/stars.rs` y `parse/winamax.rs`; las cabeceras se reconocen en `parse/mod.rs`.
  Pruebas en `tests/rooms.rs`.
- La comisión que escribe la sala tiene que salir al céntimo (`Hand::finish_with_rake`);
  además dice si lo cobrado lleva dentro la apuesta que nadie igualó.
- El número de mano de Winamax se mezcla en uno que cabe en `game_no`. El reproductor
  enseña el de la sala.
- La hora de Winamax pasa de UTC a la de España.
- «Mientras juegas» no busca las carpetas `wam.…` y `wames.…` de los programas antiguos de
  Winamax: se pueden elegir a mano.

**Para GGPoker o CoinPoker:** salen casi enteros del lector de PokerStars. Falta reconocer
su cabecera, los nombres en código, las comisiones repartidas en varios campos y el dinero
de la sala (`Hand::bonus` ya existe).

## Sin confirmar

- La carpeta exacta de PokerStars.es hoy, y si escribe `€0.05/€0.10 EUR` o sin `EUR`. Las
  muestras de las dos formas existen; hay que aceptar ambas.
- Que el programa de winamax.es use la misma carpeta y los mismos textos que el francés.
- Los títulos de las ventanas de mesa. Lo que hay visto es del estilo `Winamax Ejemplo 14`.
- Si los códigos de los rivales de GGPoker duran algo o cambian en cada mano.

## Fuentes

- PokerTracker 4:
  [PokerStars](https://docs.pokertracker.com/pt4/site-configuration/pokerstars-configuration-guide/),
  [Winamax](https://docs.pokertracker.com/pt4/site-configuration/winamax-configuration-guide/),
  [GGPoker](https://docs.pokertracker.com/pt4/site-configuration/ggpoker-configuration-guide/),
  [CoinPoker](https://docs.pokertracker.com/pt4/site-configuration/coinpoker-configuration-guide/),
  [iPoker](https://docs.pokertracker.com/pt4/site-configuration/ipoker-configuration-guide/).
- Hold'em Manager: [PokerStars](https://kb.holdemmanager.com/knowledge-base/article/pokerstars),
  [Winamax](https://kb.holdemmanager.com/knowledge-base/article/winamax). Hand2Note:
  [salas](https://hand2note.freshdesk.com/support/solutions/articles/8000054669-supported-rooms).
- Normas: [PokerStars.es](https://www.pokerstars.es/poker/sala/politica),
  [Winamax.es](https://www.winamax.es/en/hud?LICENSE=ES),
  [GGPoker](https://www.pokernews.com/news/2026/10/ggpoker-bans-huds-52622.htm),
  [cambio de PokerStars de 2025](https://rakerace.com/news/poker-rooms/2025/05/06/pokerstars-tightens-access-to-tables-and-hand-histories-here-s-what-it-means).
- Carpetas de Winamax: [Eureka](https://eureka-poker.fr/historique-mains-poker/winamax),
  [EV Lighthouse](https://evlighthouse.com/guides/find-winamax-hand-history).
