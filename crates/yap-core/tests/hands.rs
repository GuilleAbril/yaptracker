//! Manos inventadas, con los casos raros que escribe cada sala. No meter aquí manos
//! reales ni cambiándoles los nicks: la fecha, la mesa y las cartas bastan para saber
//! de quién son.

use std::path::PathBuf;
use std::sync::RwLock;
use yap_core::analyze::{PlayerRow, analyze};
use yap_core::cards;
use yap_core::hand::{Hand, HandError};
use yap_core::import::{ANONYMOUS, Report, add_texts};
use yap_core::parse::{parse, split};
use yap_core::query::{Filter, by_hole, by_limit, by_player, curve, select, total};
use yap_core::stats::{Stat, position};
use yap_core::store::Db;

const DEAD_BLIND: &str = "#Game No : 100
***** 888.es Hand History for Game 100 *****
0,05 €/0,10 € Blinds No Limit Holdem - *** 01 02 2026 09:00:00
Table Dos 6 Max (Real Money)
Seat 6 is the button
Total number of players : 5
Seat 2: Ana ( 14 € )
Seat 4: Beto ( 12,50 € )
Seat 6: Yo Mismo ( 10 € )
Seat 7: Carla ( 11 € )
Seat 9: Dani ( 8,25 € )
Carla posts small blind [0,05 €]
Dani posts big blind [0,10 €]
Beto posts dead blind [0,05 € + 0,10 €]
** Dealing down cards **
Dealt to Yo Mismo [ Kd, 4s ]
Ana folds
Beto raises [0,20 €]
Yo Mismo folds
Carla folds
Dani folds
** Summary **
First runout Beto collected [ 0,30 € ]
";

const TWO_RUNOUTS: &str = "#Game No : 101
***** 888.es Snap Poker Hand History for Game 101 *****
0,12 €/0,25 € Blinds No Limit Holdem - *** 01 02 2026 09:01:00
Table Tres 6 Max (Real Money)
Seat 1 is the button
Total number of players : 5
Seat 1: Yo ( 30 € )
Seat 2: Ana ( 12 € )
Seat 4: Beto ( 25 € )
Seat 6: Carla ( 20 € )
Seat 7: Dani ( 50 € )
Ana posts small blind [0,10 €]
Beto posts big blind [0,25 €]
** Dealing down cards **
Dealt to Yo [ 6h, 2d ]
Carla raises [0,60 €]
Dani folds
Yo folds
Ana calls [0,50 €]
Beto raises [2,15 €]
Carla calls [1,80 €]
Ana folds
** First runout **
** Dealing flop ** [ 9c, 4h, 3c ]
Beto bets [3 €]
Carla calls [3 €]
** Dealing turn ** [ Qh ]
Beto bets [6 €]
Carla raises [14,60 €]
Beto calls [8,60 €]
** Dealing river ** [ 5h ]
** Second runout **
** Dealing river ** [ Jd ]
** Summary **
Beto shows [ Td, Ts ]
Carla shows [ As, Qs ]
First runout Carla collected [ 19,29 € ]
Second runout Carla collected [ 19,28 € ]
";

const SPANISH: &str = "#Game No : 102
***** 888.es Snap Poker Hand History for Game 102 *****
0,12 €/0,25 € Blinds No Limit Holdem - *** 01 02 2026 09:02:00
Table Cuatro 6 Max (Real Money)
Seat 2 is the button
Total number of players : 3
Seat 2: Ana ( 20 € )
Seat 4: Beto ( 22,50 € )
Seat 6: Yo ( 25 € )
Beto posts small blind [0,10 €]
Yo posts big blind [0,25 €]
** Dealing down cards **
Dealt to Yo [ Qp, 8c ]
Ana raises [0,60 €]
Beto folds
Yo folds
** Summary **
Ana did not show his hand
Primero runout Ana collected [ 0,60 € ]
";

/// Todos se retiran: lo ganado incluye la apuesta final que nadie igualó.
const PARTY_UNCALLED: &str = "#Game No : 200
***** Hand History for Game 200 *****
€0.01/€0.02 EUR NL Texas Hold'em - Sunday, February 01, 12:00:00 CET 2026
Table Villa Uno de A. B. (Real Money)
Seat 6 is the button
Total number of players : 5/6
Seat 2: Ana ( €2 EUR )
Seat 6: Beto99 ( €1.50 EUR )
Seat 3: Carla ( €1.80 EUR )
Seat 5: De prueba ( €0.70 EUR )
Seat 1: yo ( €2.40 EUR )
yo posts small blind [€0.01 EUR].
Ana posts big blind [€0.02 EUR].
De prueba posts big blind + dead [0,03 €].
** Dealing down cards **
Dealt to yo [  Ac Qs ]
Carla calls [€0.02 EUR]
De prueba checks
Beto99 folds
yo raises [€0.07 EUR]
Ana folds
Carla calls [€0.06 EUR]
De prueba calls [€0.06 EUR]
** Dealing Flop ** [ 8h, Jc, Jd ]
yo checks
Carla: folds [nh]
Carla checks
De prueba bets [€0.20 EUR]
Your time bank will be activated in 6 secs. If you do not want it to be used, please act now.
yo folds
Carla folds
De prueba does not show cards.
De prueba wins €0.46 EUR
Game #201 starts.
";

/// Asientos ocultos: los nombres se deducen por el orden de acción. A la ciega
/// pequeña le falta su línea, así que no se llega a saber quién era.
const PARTY_HIDDEN: &str = "#Game No : 202
***** Hand History for Game 202 *****
€0.01/€0.02 EUR NL Texas Hold'em - Sunday, February 01, 12:05:00 CET 2026
Table Villa Dos (Real Money)
Seat 5 is the button
Total number of players : 5/6
Seat 1: Player1 ( €0.40 EUR )
Seat 4: Player4 ( €1.90 EUR )
Seat 5: Player5 ( €3 EUR )
Seat 6: Player6 ( €2.10 EUR )
Seat 2: yo ( €2 EUR )
Player1 posts small blind [€0.01 EUR].
yo posts big blind [€0.02 EUR].
** Dealing down cards **
Dealt to yo [  3d 8c ]
Ana raises [€0.06 EUR]
Beto folds
Carla folds
yo folds
Ana does not show cards.
Ana wins €0.09 EUR
Game #203 starts.
";

const PARTY_SIDE_POT: &str = "#Game No : 204
***** Hand History for Game 204 *****
NL Texas Hold'em €0.25 EUR Buy-in  - Sunday, February 01, 12:10:00 CET 2026
Table 0.25€ SPINS (999000501) Table #1 (Real Money)
Seat 3 is the button
Total number of players : 3/3
Seat 3: Ana ( 600 )
Seat 2: Beto ( 800 )
Seat 1: yo ( 1,600 )
Trny: 999000501 Level: 3
Blinds(20/40)
yo posts small blind [20].
Beto posts big blind [40].
** Dealing down cards **
Dealt to yo [  Kh Qs ]
Ana raises [120]
yo raises [620]
Beto calls [600]
Ana is all-In  [480]
** Dealing Flop ** [ 4c, 7s, 3c ]
yo is all-In  [960]
Beto is all-In  [160]
** Dealing Turn ** [ 4h ]
** Dealing River ** [ 8c ]
yo shows [ Kh, Qs ]one pair.
Beto shows [ Kd, 9c ]one pair.
Ana shows [ Qd, 5s ]one pair.
yo wins 400 chips from the side pot 1 with a pair of Fours with Queen kicker.
yo wins 1,800 chips from the main pot with one pair.
Player Ana finished in 3.
";

/// Robo del botón, 3-bet de la ciega grande, c-bet, check-raise.
const POSTFLOP: &str = "#Game No : 103
***** 888.es Hand History for Game 103 *****
0,50 €/1 € Blinds No Limit Holdem - *** 01 02 2026 10:00:00
Table Uno 6 Max (Real Money)
Seat 1 is the button
Total number of players : 3
Seat 1: Yo ( 100 € )
Seat 2: Ana ( 100 € )
Seat 3: Beto ( 100 € )
Ana posts small blind [0,50 €]
Beto posts big blind [1 €]
** Dealing down cards **
Dealt to Yo [ Ah, Kh ]
Yo raises [2,50 €]
Ana folds
Beto raises [8 €]
Yo calls [6,50 €]
** First runout **
** Dealing flop ** [ 2c, 7d, Kc ]
Beto checks
Yo bets [5 €]
Beto raises [15 €]
Yo calls [10 €]
** Dealing turn ** [ 3s ]
Beto checks
Yo checks
** Dealing river ** [ 4s ]
Beto bets [20 €]
Yo calls [20 €]
** Summary **
Beto shows [ Qc, Jc ]
Yo shows [ Ah, Kh ]
First runout Yo collected [ 86,50 € ]
";

/// Dani está ausente: se retira antes de repartir y otra vez a mitad de la mano. Beto
/// recibe una subida a su c-bet y vuelve a subir, así que conserva la iniciativa.
const SITTING_OUT: &str = "#Game No : 104
***** 888.es Hand History for Game 104 *****
0,05 €/0,10 € Blinds No Limit Holdem - *** 01 02 2026 09:03:00
Table Dos 6 Max (Real Money)
Seat 4 is the button
Total number of players : 4
Seat 2: Ana ( 20 € )
Seat 4: Beto ( 20 € )
Seat 6: Carla ( 20 € )
Seat 9: Dani ( 20 € )
Carla posts small blind [0,05 €]
Dani folds
Ana posts big blind [0,10 €]
** Dealing down cards **
Beto raises [0,30 €]
Carla folds
Dani folds
Ana calls [0,20 €]
** Dealing flop ** [ 4s, 3c, 3d ]
Ana checks
Beto bets [0,40 €]
Ana raises [1 €]
Beto raises [2 €]
Ana calls [1,40 €]
** Dealing turn ** [ 8s ]
Ana checks
Beto bets [3 €]
Ana folds
** Summary **
Beto collected [ 5,25 € ]
";

/// Lee la única mano de un texto, como hace la importación.
fn try_read(text: &str) -> Result<Hand<'_>, HandError> {
    let mut hands = split(text.as_bytes());
    let hand = hands.next().ok_or(HandError::BadHeader)?;
    assert!(hands.next().is_none());
    parse(hand)
}

fn read(text: &str) -> Hand<'_> {
    try_read(text).expect("la mano debería leerse")
}

fn nets(h: &Hand) -> Vec<(String, i64)> {
    h.seats.iter().map(|s| (String::from_utf8_lossy(s.name).into_owned(), s.net())).collect()
}

fn rows(h: &Hand) -> Vec<PlayerRow> {
    let mut r = Vec::new();
    analyze(h, &mut r);
    r
}

fn check_nets(h: &Hand, expected: &[(&str, i64)], rake: i64) {
    let expected: Vec<(String, i64)> = expected.iter().map(|(n, v)| (n.to_string(), *v)).collect();
    assert_eq!(nets(h), expected);
    assert_eq!(h.rake, rake);
}

#[test]
fn dead_small_blind_is_not_a_bet() {
    let h = read(DEAD_BLIND);
    check_nets(&h, &[("Ana", 0), ("Beto", 15), ("Yo Mismo", 0), ("Carla", -5), ("Dani", -10)], 0);
    assert!(!h.showdown);
    assert_eq!(h.hero, Some(2));
    let pos: Vec<u8> = rows(&h).iter().map(|r| r.position).collect();
    assert_eq!(pos, [2, 1, position::BTN, position::SB, position::BB]);
}

#[test]
fn both_runouts_are_collected() {
    let h = read(TWO_RUNOUTS);
    assert_eq!((h.runouts, h.snap, h.showdown), (2, true, true));
    let carla = &h.seats[3];
    assert_eq!((carla.won, carla.net()), (3857, 1857));
    // El tablero guardado es el primero.
    assert_eq!(cards::name(h.board[4]), "5h");
}

#[test]
fn spanish_suits() {
    let h = read(SPANISH);
    // `8c` es de corazones porque el cliente está en español.
    assert_eq!(h.seats[2].cards.map(cards::name), ["Qs", "8h"]);
    check_nets(&h, &[("Ana", 35), ("Beto", -10), ("Yo", -25)], 0);
}

#[test]
fn party_uncalled_bet_and_chat() {
    let h = read(PARTY_UNCALLED);
    let expected = [("Ana", -2), ("Beto99", 0), ("Carla", -8), ("De prueba", 17), ("yo", -8)];
    check_nets(&h, &expected, 1);
}

#[test]
fn party_hidden_seats() {
    let h = read(PARTY_HIDDEN);
    let expected = [("Player1", -1), ("Ana", 3), ("Beto", 0), ("Carla", 0), ("yo", -2)];
    check_nets(&h, &expected, 0);
    assert!(h.seats[0].anon && !h.showdown);
}

#[test]
fn party_side_pot() {
    let h = read(PARTY_SIDE_POT);
    assert!(h.tourney);
    assert_eq!((h.sb, h.bb), (20, 40));
    check_nets(&h, &[("Ana", -600), ("Beto", -800), ("yo", 1400)], 0);
}

#[test]
fn stat_definitions() {
    let h = read(POSTFLOP);
    let r = rows(&h);
    let (yo, ana, beto) = (r[0], r[1], r[2]);
    for s in [Stat::Vpip, Stat::Pfr, Stat::Rfi, Stat::Steal, Stat::Call3Bet, Stat::SawRiver] {
        assert_eq!(has(yo, s), DID, "{s:?}");
    }
    assert_eq!(has(yo, Stat::FoldTo3Bet), COULD);
    assert_eq!(has(yo, Stat::FourBet), COULD);
    assert_eq!(has(yo, Stat::ThreeBet), NO);
    assert_eq!(has(yo, Stat::BetMissedCbet), DID);
    assert_eq!(has(yo, Stat::Wsd), DID);

    assert_eq!(has(ana, Stat::SbFoldToSteal), DID);
    assert_eq!(has(ana, Stat::Sb3BetSteal), COULD);
    assert_eq!(has(ana, Stat::SawFlop), COULD);
    assert_eq!(has(ana, Stat::Wtsd), NO);

    for s in [Stat::ThreeBet, Stat::Bb3BetSteal, Stat::CheckRaiseFlop, Stat::Wtsd] {
        assert_eq!(has(beto, s), DID, "{s:?}");
    }
    assert_eq!(has(beto, Stat::Rfi), NO);
    assert_eq!(has(beto, Stat::CbetFlop), COULD);
    assert_eq!(has(beto, Stat::CbetTurn), NO);
    assert_eq!(has(beto, Stat::Wwsf), COULD);
}

#[test]
fn sitting_out_and_reraised_cbet() {
    let h = read(SITTING_OUT);
    check_nets(&h, &[("Ana", -270), ("Beto", 255), ("Carla", -5), ("Dani", 0)], 20);
    let rows = rows(&h);
    let seats: Vec<u8> = rows.iter().map(|r| r.seat).collect();
    assert_eq!(seats, [0, 1, 2], "quien está ausente no juega la mano");
    assert_eq!(rows[1].position, position::BTN);
    assert_ne!(rows[1].acts & Stat::CbetTurn.bit(), 0);
    assert_ne!(rows[0].acts & Stat::FoldToCbetTurn.bit(), 0);
}

/// PokerTracker 4 exporta las manos sin la línea `#Game No`.
#[test]
fn hands_split_with_or_without_marker() {
    let rooms = [DEAD_BLIND, PARTY_HIDDEN, TWO_RUNOUTS, PARTY_UNCALLED].join("\n\n");
    let exported: String =
        rooms.lines().filter(|l| !l.starts_with("#Game No")).map(|l| format!("{l}\r\n")).collect();
    for text in [rooms, exported] {
        let games: Vec<u64> = split(text.as_bytes()).map(|h| parse(h).unwrap().game_no).collect();
        assert_eq!(games, [100, 202, 101, 200]);
        assert!(!split(text.as_bytes()).any(|h| h.windows(8).any(|w| w == b"#Game No")));
    }
}

/// Un torneo gratuito no lleva «Buy-in» en la cabecera: no debe contar como cash.
#[test]
fn party_freeroll_is_a_tournament() {
    let h = read(
        "***** Hand History for Game 205 *****
NL Texas Hold'em  Trny:900 Level:20  Blinds-Antes(10K/20K -2K) - Sunday, February 01, 12:15:00 CET 2026
Table Ejemplo Freeroll (900) Table #7 (Real Money)
Seat 1 is the button
Total number of players : 2/6
Seat 1: Ana ( 400,000 )
Seat 2: Yo ( 200,500 )
Trny:900 Level:20
Blinds-Antes(10.000/20.000 -2.000)
Ana posts ante [2,000]
Yo posts ante [2,000]
Ana posts small blind [10,000].
Yo posts big blind [20,000].
** Dealing down cards **
Dealt to Yo [  Td Kh ]
Ana folds
Yo does not show cards.
Yo wins 34,000 chips
",
    );
    assert!(h.tourney);
    assert_eq!((h.sb, h.bb), (10_000, 20_000));
    check_nets(&h, &[("Ana", -12_000), ("Yo", 12_000)], 0);
}

/// partypoker a veces entrega el número de la mano pero no la mano.
#[test]
fn undelivered_hands_are_counted() {
    let text = format!("#Game No : 300\nGame #300 not available here\n\n{DEAD_BLIND}");
    let errors: Vec<_> = split(text.as_bytes()).map(|h| parse(h).err()).collect();
    assert_eq!(errors, [Some(HandError::BadHeader), None]);
}

#[test]
fn broken_hands_are_rejected() {
    // Cortada a mitad, como un archivo que la sala aún está escribiendo.
    let cut = &POSTFLOP[..POSTFLOP.find("** Summary").unwrap()];
    assert_eq!(try_read(cut).err(), Some(HandError::Incomplete));
    let wrong = POSTFLOP.replace("collected [ 86,50 € ]", "collected [ 99 € ]");
    assert_eq!(try_read(&wrong).err(), Some(HandError::Unbalanced));
    for n in 0..POSTFLOP.len() {
        // Cortada en cualquier punto, nunca debe entrar en pánico.
        split(&POSTFLOP.as_bytes()[..n]).for_each(|h| drop(parse(h)));
    }
}

/// Carpeta temporal que se borra al acabar.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("yap-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn database_survives_reopening() {
    let tmp = Temp::new("reopen");
    let shared = RwLock::new(Db::open(&tmp.0).unwrap());
    let mut report = Report::default();
    let text = |hands: &[&str]| vec![hands.join("\n").into_bytes()];
    let first = text(&[POSTFLOP, DEAD_BLIND]);
    assert_eq!(split(&first[0]).count(), 2);
    add_texts(&shared, &first, &mut report).unwrap();
    // El segundo lote repite una mano, trae jugadores nuevos y otra sala.
    let second = text(&[POSTFLOP, TWO_RUNOUTS, PARTY_HIDDEN, PARTY_SIDE_POT]);
    add_texts(&shared, &second, &mut report).unwrap();
    assert_eq!((report.added, report.duplicates), (5, 1));
    let db = shared.into_inner().unwrap();

    let again = Db::open(&tmp.0).unwrap();
    assert_eq!(again.players, db.players);
    let cash = Filter::default();
    assert_eq!(by_player(&again, &cash), by_player(&db, &cash));
    assert!(again.players.iter().any(|p| p.name == ANONYMOUS));
    assert!(!again.players.iter().any(|p| p.name.starts_with("Player")));

    for (i, h) in again.hands.iter().enumerate() {
        let raw = again.raw_text(i as u32).unwrap();
        assert_eq!(parse(raw.as_bytes()).unwrap().game_no, h.game_no);
    }
    // El torneo no cuenta en cash, y los totales cuadran por los dos caminos.
    let all = total(&again, &cash);
    assert_eq!(all.hands, 5 + 5 + 3 + 5);
    let sum: i64 = by_player(&again, &cash).iter().map(|a| a.net).sum();
    let rake: i64 = again.hands.iter().map(|h| h.rake as i64).sum();
    assert_eq!((all.net, sum), (-rake, -rake));
    // Y por cualquier forma de agruparlos.
    let split: i64 = by_limit(&again, &cash).iter().map(|(_, a)| a.net).sum();
    let holes: i64 = by_hole(&again, &cash).iter().map(|a| a.net).sum();
    assert_eq!((split, holes), (all.net, all.net));
    let rows = select(&again, &cash);
    assert_eq!(rows.len(), all.hands as usize);
    assert!(rows.is_sorted_by_key(|&i| again.rows.time[i as usize]));
    for points in [1, 4, 1000] {
        let c = curve(&again, &rows, points);
        assert_eq!((c.net[0], c.net.last()), (0, Some(&all.net)));
        assert_eq!((c.bb.last(), c.hands.last()), (Some(&all.milli_bb), Some(&all.hands)));
    }
}

#[test]
fn damaged_database_is_detected() {
    let tmp = Temp::new("damaged");
    let db = RwLock::new(Db::open(&tmp.0).unwrap());
    add_texts(&db, &[POSTFLOP.into()], &mut Report::default()).unwrap();
    let seg = tmp.0.join("000000.seg");
    let mut bytes = std::fs::read(&seg).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    std::fs::write(&seg, bytes).unwrap();
    assert!(Db::open(&tmp.0).is_err());
}

// --- Estadísticas de los HUD con más detalle ------------------------------------------

/// Seis jugadores: Carla (UTG) entra con limp, Dani sube a los limpers, Eva hace 3-bet,
/// Yo (botón) 4-bet en frío y, tras el 5-bet de Eva, se retira. Carla se retira tras su
/// limp.
const COLD_FOUR_BET: &str = "#Game No : 110
***** 888.es Hand History for Game 110 *****
0,50 €/1 € Blinds No Limit Holdem - *** 01 02 2026 10:00:00
Table Uno 6 Max (Real Money)
Seat 1 is the button
Total number of players : 6
Seat 1: Yo ( 100 € )
Seat 2: Ana ( 100 € )
Seat 3: Beto ( 100 € )
Seat 4: Carla ( 100 € )
Seat 5: Dani ( 100 € )
Seat 6: Eva ( 100 € )
Ana posts small blind [0,50 €]
Beto posts big blind [1 €]
** Dealing down cards **
Dealt to Yo [ Ah, Qh ]
Carla calls [1 €]
Dani raises [4 €]
Eva raises [12 €]
Yo raises [30 €]
Ana folds
Beto folds
Carla folds
Dani folds
Eva raises [72 €]
Yo folds
** Summary **
Eva collected [ 66,50 € ]
";

/// Carla abre, Dani paga, Eva hace squeeze y Yo lo paga en frío. Dani (el que pagó) se
/// retira ante el squeeze. En el flop, Eva apuesta y Yo se retira.
const SQUEEZE: &str = "#Game No : 111
***** 888.es Hand History for Game 111 *****
0,50 €/1 € Blinds No Limit Holdem - *** 01 02 2026 10:01:00
Table Uno 6 Max (Real Money)
Seat 1 is the button
Total number of players : 6
Seat 1: Yo ( 100 € )
Seat 2: Ana ( 100 € )
Seat 3: Beto ( 100 € )
Seat 4: Carla ( 100 € )
Seat 5: Dani ( 100 € )
Seat 6: Eva ( 100 € )
Ana posts small blind [0,50 €]
Beto posts big blind [1 €]
** Dealing down cards **
Dealt to Yo [ Jh, Jd ]
Carla raises [3 €]
Dani calls [3 €]
Eva raises [12 €]
Yo calls [12 €]
Ana folds
Beto folds
Carla folds
Dani folds
** Dealing flop ** [ 2c, 7d, Kc ]
Eva bets [15 €]
Yo folds
** Summary **
Eva collected [ 31,50 € ]
";

/// Yo abre a 2 ciegas desde el botón; Ana se retira y Beto paga. C-bet pequeña en
/// posición, Beto pasa y sube, Yo se retira.
const SMALL_CBET_RAISED: &str = "#Game No : 112
***** 888.es Hand History for Game 112 *****
0,50 €/1 € Blinds No Limit Holdem - *** 01 02 2026 10:02:00
Table Uno 6 Max (Real Money)
Seat 1 is the button
Total number of players : 3
Seat 1: Yo ( 100 € )
Seat 2: Ana ( 100 € )
Seat 3: Beto ( 100 € )
Ana posts small blind [0,50 €]
Beto posts big blind [1 €]
** Dealing down cards **
Dealt to Yo [ Ah, Kh ]
Yo raises [2 €]
Ana folds
Beto calls [1 €]
** Dealing flop ** [ 2c, 7d, Kc ]
Beto checks
Yo bets [1 €]
Beto raises [4 €]
Yo folds
** Summary **
Beto collected [ 6,50 € ]
";

/// Yo abre y no hace c-bet; en el turn apuesta (c-bet retrasada), en el river apuesta
/// más que el bote, Beto paga y Yo gana en el showdown.
const DELAYED_CBET: &str = "#Game No : 113
***** 888.es Hand History for Game 113 *****
0,50 €/1 € Blinds No Limit Holdem - *** 01 02 2026 10:03:00
Table Uno 6 Max (Real Money)
Seat 1 is the button
Total number of players : 3
Seat 1: Yo ( 100 € )
Seat 2: Ana ( 100 € )
Seat 3: Beto ( 100 € )
Ana posts small blind [0,50 €]
Beto posts big blind [1 €]
** Dealing down cards **
Dealt to Yo [ Kh, Qh ]
Yo raises [3 €]
Ana folds
Beto calls [2 €]
** Dealing flop ** [ 2c, 7d, Kc ]
Beto checks
Yo checks
** Dealing turn ** [ 3s ]
Beto checks
Yo bets [4 €]
Beto calls [4 €]
** Dealing river ** [ 4s ]
Beto checks
Yo bets [20 €]
Beto calls [20 €]
** Summary **
Beto shows [ 9c, 9d ]
Yo shows [ Kh, Qh ]
Yo collected [ 54,50 € ]
";

/// Ana completa desde la ciega pequeña (limp), apuesta el flop y Beto se retira.
const LIMP_CBET: &str = "#Game No : 114
***** 888.es Hand History for Game 114 *****
0,50 €/1 € Blinds No Limit Holdem - *** 01 02 2026 10:04:00
Table Uno 6 Max (Real Money)
Seat 1 is the button
Total number of players : 3
Seat 1: Yo ( 100 € )
Seat 2: Ana ( 100 € )
Seat 3: Beto ( 100 € )
Ana posts small blind [0,50 €]
Beto posts big blind [1 €]
** Dealing down cards **
Dealt to Yo [ 7h, 2d ]
Yo folds
Ana calls [0,50 €]
Beto checks
** Dealing flop ** [ 2c, 7d, Kc ]
Ana bets [1 €]
Beto folds
** Summary **
Ana collected [ 2 € ]
";

/// Ana abre desde la ciega pequeña, pasa el flop y se retira ante la apuesta de Beto.
const CHECK_FOLD_INIT: &str = "#Game No : 115
***** 888.es Hand History for Game 115 *****
0,50 €/1 € Blinds No Limit Holdem - *** 01 02 2026 10:05:00
Table Uno 6 Max (Real Money)
Seat 1 is the button
Total number of players : 3
Seat 1: Yo ( 100 € )
Seat 2: Ana ( 100 € )
Seat 3: Beto ( 100 € )
Ana posts small blind [0,50 €]
Beto posts big blind [1 €]
** Dealing down cards **
Dealt to Yo [ 7h, 2d ]
Yo folds
Ana raises [2,50 €]
Beto calls [2 €]
** Dealing flop ** [ 2c, 7d, Kc ]
Ana checks
Beto bets [2 €]
Ana folds
** Summary **
Beto collected [ 6 € ]
";

/// Una fila de la mano por el nick.
fn row_of(h: &Hand, rows: &[PlayerRow], name: &str) -> PlayerRow {
    *rows.iter().find(|r| h.seats[r.seat as usize].name == name.as_bytes()).expect(name)
}

/// (tuvo la ocasión, lo hizo)
fn has(r: PlayerRow, s: Stat) -> (bool, bool) {
    (r.opps & s.bit() != 0, r.acts & s.bit() != 0)
}
const DID: (bool, bool) = (true, true);
const COULD: (bool, bool) = (true, false);
const NO: (bool, bool) = (false, false);

#[test]
fn hud_preflop_stats() {
    let h = read(COLD_FOUR_BET);
    let r = rows(&h);
    let p = |n| row_of(&h, &r, n);
    assert_eq!(has(p("Carla"), Stat::LimpFold), DID);
    assert_eq!(has(p("Dani"), Stat::RaiseLimpers), DID);
    assert_eq!(has(p("Yo"), Stat::ColdFourBet), DID);
    assert_eq!(has(p("Yo"), Stat::ColdCall3Bet), COULD);
    assert_eq!(has(p("Yo"), Stat::FoldTo5Bet), DID);
    assert_eq!(has(p("Eva"), Stat::FoldTo5Bet), NO);
    assert_eq!(has(p("Eva"), Stat::ColdFourBet), NO, "el 3-bet no es en frío");
    // Quien entró primero fue Carla, con limp, desde UTG: igual para todos.
    assert!(
        r.iter().all(|x| x.opener == 3),
        "{:?}",
        r.iter().map(|x| x.opener).collect::<Vec<_>>()
    );

    let h = read(SQUEEZE);
    let r = rows(&h);
    let p = |n| row_of(&h, &r, n);
    assert_eq!(has(p("Eva"), Stat::Squeeze), DID);
    assert_eq!(has(p("Yo"), Stat::ColdCall3Bet), DID);
    assert_eq!(has(p("Ana"), Stat::ColdCall3Bet), COULD);
    assert_eq!(has(p("Dani"), Stat::FoldToSqueeze), DID);
    assert_eq!(has(p("Carla"), Stat::FoldToSqueeze), NO, "abrió: es fold al 3-bet");
    assert_eq!(has(p("Carla"), Stat::FoldTo3Bet), DID);

    let h = read(SMALL_CBET_RAISED);
    let r = rows(&h);
    let p = |n| row_of(&h, &r, n);
    assert_eq!(has(p("Ana"), Stat::FoldToSmallOpen), DID);
    assert_eq!(has(p("Beto"), Stat::FoldToSmallOpen), COULD);
    assert!(r.iter().all(|x| x.opener == position::BTN));
}

#[test]
fn hud_postflop_stats() {
    let h = read(SMALL_CBET_RAISED);
    let r = rows(&h);
    let p = |n| row_of(&h, &r, n);
    assert_eq!(has(p("Yo"), Stat::CbetFlopIp), DID);
    assert_eq!(has(p("Yo"), Stat::CbetFlopOop), NO);
    assert_eq!(has(p("Yo"), Stat::FoldToRaiseCbetFlop), DID);
    assert_eq!(has(p("Beto"), Stat::FoldToCbetFlopOop), COULD);
    assert_eq!(has(p("Beto"), Stat::FoldToCbetFlopIp), NO);
    assert_eq!(has(p("Beto"), Stat::FoldToSmallCbetFlop), COULD);
    assert_eq!(has(p("Beto"), Stat::CheckFoldFlop), COULD);

    let h = read(SQUEEZE);
    let r = rows(&h);
    let p = |n| row_of(&h, &r, n);
    // Eva habla antes que Yo: c-bet fuera de posición, y no pequeña.
    assert_eq!(has(p("Eva"), Stat::CbetFlopOop), DID);
    assert_eq!(has(p("Yo"), Stat::FoldToCbetFlopIp), DID);
    assert_eq!(has(p("Yo"), Stat::FoldToSmallCbetFlop), NO);

    let h = read(DELAYED_CBET);
    let r = rows(&h);
    let p = |n| row_of(&h, &r, n);
    assert_eq!(has(p("Yo"), Stat::CbetFlopIp), COULD);
    assert_eq!(has(p("Yo"), Stat::DelayedCbet), DID);
    assert_eq!(has(p("Yo"), Stat::RiverBet), DID);
    assert_eq!(has(p("Yo"), Stat::WsdBetRiver), DID);
    assert_eq!(has(p("Beto"), Stat::FoldToRiverBet), COULD);
    assert_eq!(has(p("Beto"), Stat::FoldToRiverOverbet), COULD);
    assert_eq!(has(p("Beto"), Stat::FoldToRiverSmallBet), NO);
    assert_eq!(has(p("Beto"), Stat::WsdBetRiver), NO);

    let h = read(LIMP_CBET);
    let r = rows(&h);
    let p = |n| row_of(&h, &r, n);
    assert_eq!(has(p("Ana"), Stat::LimpCbet), DID);
    assert_eq!(has(p("Beto"), Stat::FoldToLimpCbet), DID);
    assert!(r.iter().all(|x| x.opener == position::SB));

    let h = read(CHECK_FOLD_INIT);
    let r = rows(&h);
    let p = |n| row_of(&h, &r, n);
    assert_eq!(has(p("Ana"), Stat::CbetFlopOop), COULD);
    assert_eq!(has(p("Ana"), Stat::CheckFoldFlopInit), DID);
    assert_eq!(has(p("Ana"), Stat::CheckFoldFlop), NO, "es la que abrió");
    assert_eq!(has(p("Beto"), Stat::BetMissedCbet), DID);
}
