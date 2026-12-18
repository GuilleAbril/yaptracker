//! Lectores de PokerStars y Winamax, con los casos raros de `docs/formatos-salas.md`.
//! Manos, nicks, mesas y números inventados.

use yap_core::analyze::analyze;
use yap_core::cards;
use yap_core::ev;
use yap_core::hand::{Act, Hand, HandError, Site, Street};
use yap_core::parse::{parse, split};
use yap_core::stats::Stat;

/// La misma mano en las dos salas: se apuestan 3 € en el turn y nadie los iguala.
const STARS: &str = "\u{feff}PokerStars Hand #999000000001:  Hold'em No Limit (€0.05/€0.10 EUR) - 2026/12/01 21:30:15 CET [2026/12/01 15:30:15 ET]
Table 'L'Ejemplo IV' 6-max Seat #3 is the button
Seat 1: Ana (R) (€10 in chips) 
Seat 2: pez: dorado (€8.40 in chips) 
Seat 3: Yo Mismo (€12.35 in chips) 
Seat 4: Beto77 (€10 in chips) 
Seat 5: Kiko (€5.20 in chips) is sitting out
Seat 6: Luz (€10.15 in chips) 
Beto77: posts small blind €0.05
Luz: posts big blind €0.10
*** HOLE CARDS ***
Dealt to Yo Mismo [Ah Kd]
Ana (R): folds 
pez: dorado: raises €0.20 to €0.30
Yo Mismo: raises €0.60 to €0.90
Beto77: folds 
Beto77 said, \"Nadie: folds\"
Luz: folds 
Luz leaves the table
pez: dorado: calls €0.60
*** FLOP *** [Kc 7d 2s]
pez: dorado: checks 
Yo Mismo: bets €1.20
pez: dorado: calls €1.20
*** TURN *** [Kc 7d 2s] []
pez: dorado: checks 
Yo Mismo: bets €3
pez: dorado: folds [Qh Qs]
Uncalled bet (€3) returned to Yo Mismo
Yo Mismo collected €4.14 from pot
Yo Mismo: doesn't show hand 
*** SUMMARY ***
Total pot €4.35 | Rake €0.21 
Board [Kc 7d 2s 9h]
Seat 1: Ana (R) folded before Flop (didn't bet)
Seat 2: pez: dorado folded on the Turn
Seat 3: Yo Mismo (button) collected (€4.14)
Seat 4: Beto77 (small blind) folded before Flop
Seat 6: Luz (big blind) folded before Flop
";

const WINAMAX: &str = "Winamax Poker - CashGame - HandId: #99900001-12-1796157015 - Holdem no limit (0.05€/0.10€) - 2026/12/01 20:30:15 UTC
Table: 'Ejemplo 02' 6-max (real money) Seat #3 is the button
Seat 1: Ana (R) (10€)
Seat 2: pez dorado (8.40€)
Seat 3: Yo Mismo (12.35€)
Seat 4: Beto77 (10€)
Seat 5: Kiko (5.20€)
Seat 6: Luz (10.15€)
*** ANTE/BLINDS ***
Beto77 posts small blind 0.05€
Luz posts big blind 0.10€
Dealt to Yo Mismo [Ah Kd]
*** PRE-FLOP *** 
Ana (R) folds
pez dorado raises 0.20€ to 0.30€
Yo Mismo raises 0.60€ to 0.90€
Beto77 folds
Luz folds
pez dorado calls 0.60€
*** FLOP *** [Kc 7d 2s]
pez dorado checks
Yo Mismo bets 1.20€
pez dorado calls 1.20€
*** TURN *** [Kc 7d 2s][9h]
pez dorado checks
Yo Mismo bets 3€
pez dorado folds
Yo Mismo collected 7.14€ from pot
*** SUMMARY ***
Total pot 7.14€ | Rake 0.21€
Board: [Kc 7d 2s 9h]
Seat 3: Yo Mismo (button) won 7.14€
";

/// All-in de tres con fichas distintas. Quien tiene más pierde, pero recupera lo que
/// nadie le igualó: en PokerStars, aparte; en Winamax, como si ganara un bote lateral.
const STARS_ALL_IN: &str = "PokerStars Hand #999000000002: Tournament #999000301, €4.50+€4.50+€1.00 EUR Hold'em No Limit - Level II (50/100) - 2026/12/01 9:05:07 CET [2026/12/01 3:05:07 ET]
Table '999000301 7' 9-max Seat #1 is the button
Seat 1: Ana (1500 in chips, €4.50 bounty)
Seat 2: Beto (600 in chips, €4.50 bounty)
Seat 3: Yo (2000 in chips, €9.25 bounty)
Seat 4: Luz (800 in chips, €4.50 bounty) is sitting out
Ana: posts the ante 10
Beto: posts the ante 10
Yo: posts the ante 10
Luz: posts the ante 10
Beto: posts small blind 50
Yo: posts big blind 100
*** HOLE CARDS ***
Dealt to Yo [As Ah]
Luz: folds
Ana: raises 1390 to 1490 and is all-in
Beto: calls 540 and is all-in
Yo: raises 500 to 1990 and is all-in
Uncalled bet (500) returned to Yo
*** FLOP *** [Kc 7d 2s]
*** TURN *** [Kc 7d 2s] [9h]
*** RIVER *** [Kc 7d 2s 9h] [3c]
*** SHOW DOWN ***
Yo: shows [As Ah] (a pair of Aces)
Ana: shows [Ks Kh] (three of a kind, Kings)
Ana collected 1800 from side pot
Beto: mucks hand
Ana collected 1810 from main pot
Beto finished the tournament in 44th place
Ana wins €2.25 for eliminating Beto and their own bounty increases by €2.25 to €6.75
*** SUMMARY ***
Total pot 3610 Main pot 1810. Side pot 1800. | Rake 0
Board [Kc 7d 2s 9h 3c]
Seat 1: Ana (button) showed [Ks Kh] and won (3610) with three of a kind, Kings
Seat 2: Beto (small blind) mucked [Qs Qh]
Seat 3: Yo (big blind) showed [As Ah] and lost with a pair of Aces
Seat 4: Luz folded before Flop (didn't bet)
";

const WINAMAX_ALL_IN: &str = "Winamax Poker - Tournament \"HandId: #1 - trampa\" buyIn: 4.50€ + 0.50€ level: 2 - HandId: #4307527861450309633-7-1796112307 - Holdem no limit (10/50/100) - 2026/07/01 08:05:07 UTC
Table: 'Expresso(999000401)#0' 3-max (real money) Seat #1 is the button
Seat 1: Ana (1500, 4.50€ bounty)
Seat 2: Beto (600, 4.50€ bounty)
Seat 3: Yo (2000, 9.25€ bounty)
*** ANTE/BLINDS ***
Ana posts ante 10
Beto posts ante 10
Yo posts ante 10
Beto posts small blind 50
Yo posts big blind 100
Dealt to Yo [As Ah]
*** PRE-FLOP ***
Ana raises 1390 to 1490 and is all-in
Beto calls 540 and is all-in
Yo raises 500 to 1990 and is all-in
*** FLOP *** [Kc 7d 2s]
*** TURN *** [Kc 7d 2s][9h]
*** RIVER *** [Kc 7d 2s 9h][3c]
*** SHOW DOWN ***
Yo shows [As Ah] (One pair : Aces)
Ana shows [Ks Kh] (Trips of Kings)
Beto shows [Qs Qh] (One pair : Queens)
Yo collected 500 from side pot 2
Ana collected 1800 from side pot 1
Ana collected 1800 from main pot
*** SUMMARY ***
Total pot 4.10k | No rake
Board: [Kc 7d 2s 9h 3c]
Seat 1: Ana (button) showed [Ks Kh] and won 3600 with Trips of Kings
Seat 2: Beto (small blind) showed [Qs Qh] and lost with One pair : Queens
Seat 3: Yo (big blind) showed [As Ah] and won 500 with One pair : Aces
";

fn read(text: &str) -> Hand<'_> {
    parse(split(text.as_bytes()).next().expect("una mano")).expect("mano válida")
}

fn fails(text: &str) -> HandError {
    parse(split(text.as_bytes()).next().expect("una mano")).expect_err("mano no válida")
}

/// Lo que gana o pierde cada uno de los que juegan la mano.
fn nets(h: &Hand) -> Vec<(String, i64)> {
    let name = |n: &[u8]| String::from_utf8_lossy(n).into_owned();
    h.seats.iter().filter(|s| s.active).map(|s| (name(s.name), s.net())).collect()
}

fn net(h: &Hand, name: &str) -> i64 {
    nets(h).into_iter().find(|n| n.0 == name).expect("juega la mano").1
}

fn card(c: u8) -> String {
    cards::name(c)
}

#[test]
fn same_hand_in_both_rooms() {
    for (text, site, pez) in
        [(STARS, Site::PokerStars, "pez: dorado"), (WINAMAX, Site::Winamax, "pez dorado")]
    {
        let h = read(text);
        assert_eq!((h.site, h.sb, h.bb, h.rake), (site, 5, 10, 21));
        assert_eq!((h.button, h.max_seats, h.tourney, h.snap), (3, 6, false, false));
        // Las dos a las 21:30:15 de aquí, aunque Winamax escriba las 20:30:15 UTC.
        assert_eq!(h.time, 1796157015 + 3600);
        // Kiko está sentado, pero no juega.
        assert_eq!(
            nets(&h),
            [
                ("Ana (R)".to_string(), 0),
                (pez.to_string(), -210),
                ("Yo Mismo".to_string(), 204),
                ("Beto77".to_string(), -5),
                ("Luz".to_string(), -10),
            ]
        );
        let me = &h.seats[h.hero.unwrap() as usize];
        assert_eq!((me.won, me.returned), (414, 300));
        assert_eq!((card(me.cards[0]), card(me.cards[1])), ("Ah".into(), "Kd".into()));
        // En PokerStars la carta del turn falta en su línea y está en el resumen.
        assert_eq!(h.street, Street::Turn);
        assert_eq!(card(h.board[3]), "9h");
        assert_eq!(h.board[4], cards::NONE);
        assert!(!h.showdown);
        let raises: Vec<i64> =
            h.actions.iter().filter(|a| a.act == Act::Raise).map(|a| a.amount).collect();
        assert_eq!(raises, [30, 90]);
    }
    assert_eq!(read(STARS).table, b"L'Ejemplo IV");
    assert_eq!(read(WINAMAX).table, b"Ejemplo 02");
    // El que se retira enseñando las cartas.
    assert_eq!(card(read(STARS).seats[1].cards[0]), "Qh");
}

#[test]
fn losing_all_in_with_more_chips_is_not_a_win() {
    for (text, luz) in [(STARS_ALL_IN, 10), (WINAMAX_ALL_IN, 0)] {
        let h = read(text);
        assert_eq!((h.tourney, h.sb, h.bb, h.rake, h.showdown), (true, 50, 100, 0, true));
        assert_eq!((net(&h, "Ana"), net(&h, "Beto")), (2100 + luz, -600));
        assert_eq!(net(&h, "Yo"), -1500);
        let yo = &h.seats[2];
        assert_eq!((yo.won, yo.returned), (0, 500));
        let mut rows = Vec::new();
        analyze(&h, &mut rows);
        let yo = rows.iter().find(|r| r.seat == 2).unwrap();
        assert_eq!(yo.acts & Stat::Wsd.bit(), 0);
        // Las del que no enseña, del resumen; y con las tres se puede calcular el EV.
        assert_eq!(card(h.seats[1].cards[0]), "Qs");
        let ev = ev::all_in(&h).expect("all-in antes del flop");
        assert!((ev.net.iter().sum::<i64>()).abs() <= 2);
        assert!(ev.net[2] > 0);
    }
    // Torneo: la hora con una cifra, y en julio son dos horas más que UTC.
    assert_eq!(read(STARS_ALL_IN).time % 86400, 9 * 3600 + 5 * 60 + 7);
    assert_eq!(read(WINAMAX_ALL_IN).time % 86400, 10 * 3600 + 5 * 60 + 7);
}

#[test]
fn daylight_saving_changes_on_the_last_sunday() {
    let at = |utc: &str| {
        let t = WINAMAX.replace("2026/12/01 20:30:15", utc);
        read(&t).time
    };
    // El 29 de marzo de 2026 a las 2:00 pasan a ser las 3:00; el 25 de octubre, al revés.
    assert_eq!(at("2026/03/29 01:00:00") - at("2026/03/29 00:59:59"), 3601);
    assert_eq!(at("2026/10/25 00:59:59") - at("2026/10/25 01:00:00"), 3599);
}

#[test]
fn stars_dead_blinds() {
    let t = STARS
        .replace(
            "Luz: posts big blind €0.10\n",
            "Luz: posts big blind €0.10\nAna (R): posts small & big blinds €0.15\n",
        )
        .replace("Ana (R): folds", "Ana (R): raises €0.10 to €0.20")
        .replace("raises €0.20 to €0.30", "raises €0.10 to €0.30")
        .replace("Luz: folds", "Luz: folds \nAna (R): folds")
        .replace("€4.14 from", "€4.39 from")
        .replace("€4.35 | Rake", "€4.60 | Rake");
    let h = read(&t);
    // 0,05 muertos + 0,10 de la ciega + 0,10 para subir a 0,20.
    assert_eq!(net(&h, "Ana (R)"), -25);
    assert_eq!(h.actions[2].dead, 5);
}

#[test]
fn winamax_dead_small_blind_counts_in_raise_to() {
    // El «to» de quien debía la pequeña la incluye: 0,35 son 0,30 en la calle.
    let t = WINAMAX
        .replace("Dealt to", "pez dorado posts small blind 0.05€ out of position\nDealt to")
        .replace("raises 0.20€ to 0.30€", "raises 0.20€ to 0.35€")
        .replace("7.14€", "7.19€");
    let h = read(&t);
    assert_eq!(net(&h, "pez dorado"), -215);
    assert_eq!((h.actions[2].amount, h.actions[2].dead), (5, 5));
    // Las dos ciegas juntas escritas como pequeña: la grande sí cuenta en la calle.
    let t = WINAMAX
        .replace("Dealt to", "pez dorado posts small blind 0.15€ out of position\npez dorado posts big blind 0€ out of position\nDealt to")
        .replace("raises 0.20€ to 0.30€", "raises 0.20€ to 0.35€")
        .replace("7.14€", "7.19€");
    let h = read(&t);
    assert_eq!(net(&h, "pez dorado"), -215);
    assert_eq!((h.actions[2].amount, h.actions[2].dead), (15, 5));
}

#[test]
fn winamax_money_from_the_room() {
    let t = WINAMAX
        .replace("CashGame", "ESCAPE \"Ejemplo\"")
        .replace("*** ANTE/BLINDS ***", "*** ANTE/BLINDS ***\nEscape to Pot: total 0.50€")
        .replace("7.14€", "7.64€");
    let h = read(&t);
    assert!(h.snap);
    assert_eq!((h.bonus, h.rake, net(&h, "Yo Mismo")), (50, 21, 254));
}

#[test]
fn winamax_hidden_names_and_hand_numbers() {
    let hidden = WINAMAX.replace("pez dorado", "Incognito 2");
    let h = read(&hidden);
    let anon: Vec<bool> = h.seats.iter().map(|s| s.anon).collect();
    assert_eq!(anon, [false, true, false, false, false, false]);
    // El número sale de los tres que escribe la sala, siempre igual.
    assert_eq!(read(WINAMAX).game_no, read(&hidden).game_no);
    let next = WINAMAX.replace("99900001-12-", "99900001-13-");
    assert_ne!(read(WINAMAX).game_no, read(&next).game_no);
}

#[test]
fn stars_run_it_twice_and_cash_out() {
    let twice = STARS_ALL_IN
        .replace("*** FLOP", "*** FIRST FLOP")
        .replace("*** TURN", "*** FIRST TURN")
        .replace("*** RIVER", "*** FIRST RIVER")
        .replace("*** SHOW DOWN", "*** SECOND FLOP *** [Ad 4d 5d]\n*** SECOND TURN *** [Ad 4d 5d] [6d]\n*** FIRST SHOW DOWN")
        .replace("Beto finished", "*** SECOND SHOW DOWN ***\nBeto finished")
        .replace("Board [", "FIRST Board [");
    let h = read(&twice);
    assert_eq!((h.runouts, card(h.board[0]), net(&h, "Ana")), (2, "Kc".into(), 2110));

    // Ana vendió su parte: gana el bote, pero se lleva lo que le pagó la sala. Como el
    // bote no se entrega, lo cobrado solo está en el resumen.
    let sold = STARS_ALL_IN
        .replace("Ana collected 1800 from side pot\n", "")
        .replace(
            "Ana collected 1810 from main pot",
            "Ana cashed out the hand for 1200 | Cash Out Fee 12",
        )
        .replace(
            "with three of a kind, Kings\n",
            "with three of a kind, Kings (pot not awarded as player cashed out)\n",
        );
    let h = read(&sold);
    assert_eq!((h.seats[0].won, h.rake, net(&h, "Ana")), (3610, 0, -300));
}

#[test]
fn unsupported_or_broken_hands() {
    let omaha = STARS.replace("Hold'em No Limit", "Omaha Pot Limit");
    assert_eq!(fails(&omaha), HandError::Unsupported);
    let split = STARS.replace("Hold'em No Limit", "Split Hold'em No Limit");
    assert_eq!(fails(&split), HandError::Unsupported);
    let omaha = WINAMAX.replace("Holdem no limit", "Omaha pot limit");
    assert_eq!(fails(&omaha), HandError::Unsupported);
    let cancelled = STARS.replace("Yo Mismo collected €4.14 from pot", "Hand cancelled");
    assert_eq!(fails(&cancelled), HandError::Aborted);
    for (text, bet) in [(STARS, "Yo Mismo: bets €1.20\n"), (WINAMAX, "Yo Mismo bets 1.20€\n")] {
        // Falta una línea: la comisión ya no cuadra.
        assert_eq!(fails(&text.replace(bet, "")), HandError::Unbalanced);
        // Cortada antes del total.
        let cut = text.find("Total pot").unwrap();
        assert_eq!(fails(&text[..cut]), HandError::Incomplete);
        // Actúa alguien que no está sentado, también si era el que más se parece.
        let gone = text.lines().filter(|l| !l.starts_with("Seat 4: Beto77")).collect::<Vec<_>>();
        assert_eq!(fails(&gone.join("\n")), HandError::UnknownPlayer);
    }
}

#[test]
fn files_with_several_rooms_and_summaries() {
    // Seguidas, con el resumen de un torneo en medio (que no es una mano) y con el
    // formato de lo que manda PokerStars por correo.
    let mail = STARS_ALL_IN.replace('\n', "\n ");
    let all = format!(
        "{STARS}\n\n\n{WINAMAX}\n\nWinamax Poker - Tournament summary : Expresso(999000401)\nPlayer : Yo\n\n\n*********** # 1 **************\n {mail}\n\n{WINAMAX_ALL_IN}"
    );
    let hands: Vec<_> = split(all.as_bytes()).map(|t| parse(t).map(|h| h.site as u8)).collect();
    assert_eq!(hands, [Ok(3), Ok(4), Ok(3), Ok(4)]);
    assert_eq!(split(b"PokerStars Tournament #999000301, No Limit Hold'em\r\n").count(), 0);
}
