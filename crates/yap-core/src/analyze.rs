//! Convierte una mano en una fila por jugador, con todas sus decisiones ya
//! clasificadas en bits. Las definiciones de cada estadística viven aquí.

use crate::hand::{Act, Hand, Street};
use crate::stats::{Stat, on_street, position};

/// Lo que se guarda de un jugador en una mano (salvo quién es y qué mano).
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct PlayerRow {
    /// Índice en `Hand::seats`.
    pub seat: u8,
    pub net: i32,
    /// Ganancia con los all-in repartidos por equity (ver `ev`); si no hubo, `net`.
    pub ev: i32,
    pub stack: u32,
    pub opps: u128,
    pub acts: u128,
    pub aggr: u32,
    pub position: u8,
    /// Posición de quien entró primero en el bote antes del flop (subiendo o con limp),
    /// igual para todos los de la mano; `position::NONE` si nadie entró. Permite las
    /// estadísticas contra una posición («3-bet del botón contra el CO»).
    pub opener: u8,
    pub hole: [u8; 2],
}

/// `aggr` guarda recuentos postflop en grupos de 4 bits: apuestas+subidas e
/// igualadas por calle (flop, turn, river), y si se retiró.
pub const AGGR_BETS: [u32; 3] = [0, 8, 16];
pub const AGGR_CALLS: [u32; 3] = [4, 12, 20];
pub const AGGR_FOLD: u32 = 24;

/// Apuesta pequeña: hasta este % del bote. Sobreapuesta: más del 100 %.
const SMALL_BET_PCT: i64 = 35;

#[derive(Clone, Copy, Default)]
struct P {
    opps: u128,
    acts: u128,
    aggr: u32,
    /// Fichas que le quedan detrás.
    behind: i64,
    folded: bool,
    /// Ha actuado / ha pasado en la calle actual.
    acted: bool,
    checked: bool,
    position: u8,
    /// Antes del flop: ha igualado o subido; ha hecho limp (y aún no le han subido);
    /// igualó la apertura.
    entered: bool,
    limped: bool,
    called_open: bool,
    /// En la calle actual: ha apostado o subido; ya tuvo ocasión de retirarse ante una
    /// subida a eso; ya pasó y tuvo que responder a una apuesta.
    bet_here: bool,
    faced_raise: bool,
    check_faced: bool,
    /// Ha apostado o subido en el river / ha subido en el river.
    bet_river: bool,
    raised_river: bool,
}

impl P {
    fn opp(&mut self, bit: u128, did: bool) {
        self.opps |= bit;
        if did {
            self.acts |= bit;
        }
    }

    fn count(&mut self, shift: u32) {
        if self.aggr >> shift & 15 < 15 {
            self.aggr += 1 << shift;
        }
    }
}

/// Lo que pasa de una calle a la siguiente.
#[derive(Clone, Copy, Default)]
struct Ctx {
    /// Último en subir antes del flop.
    pf_aggressor: Option<usize>,
    /// Primero en entrar en el bote antes del flop.
    first_in: Option<usize>,
    /// Nadie subió antes del flop.
    limped: bool,
    /// Quien puede hacer c-bet en esta calle (ver `postflop`).
    cbettor: Option<usize>,
    /// El agresor preflop pasó un flop sin apuestas: puede hacer c-bet retrasada.
    delayed: Option<usize>,
    /// Último en apostar o subir en la calle anterior.
    last_aggressor: Option<usize>,
}

pub fn analyze(h: &Hand, rows: &mut Vec<PlayerRow>) {
    let mut p = [P::default(); 10];
    for (p, s) in p.iter_mut().zip(&h.seats) {
        // Quien estaba sentado sin jugar cuenta como retirado.
        (p.behind, p.folded) = (s.stack, !s.active);
    }
    positions(h, &mut p);

    let n = h.seats.len();
    let mut start = 0;
    let mut ctx = preflop(h, &mut p[..n], &mut start);
    ctx.cbettor = ctx.pf_aggressor;
    for street in [Street::Flop, Street::Turn, Street::River] {
        if h.street < street {
            break;
        }
        postflop(h, &mut p[..n], street, &mut ctx, &mut start);
    }
    let opener = ctx.first_in.map_or(position::NONE, |i| p[i].position);

    for (i, s) in h.seats.iter().enumerate().filter(|(_, s)| s.active) {
        let p = &mut p[i];
        let saw_flop = p.acts & Stat::SawFlop.bit() != 0;
        p.opp(Stat::SawFlop.bit(), saw_flop);
        if p.acts & Stat::SawTurn.bit() != 0 {
            p.opp(Stat::SawRiver.bit(), false);
        }
        if saw_flop {
            p.opp(Stat::SawTurn.bit(), false);
            let showdown = h.showdown && !s.folded;
            p.opp(Stat::Wtsd.bit(), showdown);
            p.opp(Stat::Wwsf.bit(), s.won > 0);
            if showdown {
                p.opp(Stat::Wsd.bit(), s.won > 0);
                if p.bet_river {
                    p.opp(Stat::WsdBetRiver.bit(), s.won > 0);
                }
                if p.raised_river {
                    p.opp(Stat::WsdRaiseRiver.bit(), s.won > 0);
                }
            }
        }
        let net = s.net().clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        rows.push(PlayerRow {
            seat: i as u8,
            net,
            ev: net,
            stack: s.stack.clamp(0, u32::MAX as i64) as u32,
            opps: p.opps,
            acts: p.acts,
            aggr: p.aggr,
            position: p.position,
            opener,
            hole: s.cards,
        });
    }
}

/// Las ciegas, según quién las puso; el resto, contando hacia atrás desde el último
/// en hablar. Así el botón muerto o un asiento vacío no descolocan a nadie.
fn positions(h: &Hand, p: &mut [P; 10]) {
    let find = |act| h.actions.iter().find(|a| a.act == act).map(|a| a.seat as usize);
    let (sb, bb) = (find(Act::PostSb), find(Act::PostBb));
    let mut order: arrayvec::ArrayVec<usize, 10> = (0..h.seats.len())
        .filter(|&i| h.seats[i].active && Some(i) != sb && Some(i) != bb)
        .collect();
    // Distancia en sentido horario desde el botón; el propio botón es el último.
    order.sort_by_key(|&i| (h.seats[i].no as u32 + 63 - h.button as u32 % 32) % 32);
    for (k, &i) in order.iter().rev().enumerate() {
        p[i].position = (k as u8).min(position::SB - 1);
    }
    if let Some(i) = sb {
        p[i].position = position::SB;
    }
    if let Some(i) = bb {
        p[i].position = position::BB;
    }
}

/// ¿Queda alguien más con fichas a quien tenga sentido subirle?
fn someone_can_call(p: &[P], me: usize) -> bool {
    p.iter().enumerate().any(|(i, q)| i != me && !q.folded && q.behind > 0)
}

/// Antes del flop. `start` avanza hasta la primera acción de la calle siguiente.
fn preflop(h: &Hand, p: &mut [P], start: &mut usize) -> Ctx {
    let mut put = [0i64; 10];
    let (mut level, mut limpers, mut callers) = (0, 0, 0);
    let (mut opener, mut last, mut first_in) = (None, None, None);
    // Quien hizo 3-bet (4-bet), mientras no haya respondido a una 4-bet (5-bet) o más.
    let mut three_bettor = None;
    let mut four_bettor = None;
    let mut open_is_steal = false;
    // El 3-bet fue un squeeze (había quien igualó la apertura).
    let mut squeezed = false;

    for a in h.actions.iter().take_while(|a| a.street == Street::Preflop) {
        *start += 1;
        let i = a.seat as usize;
        let top = put.iter().max().copied().unwrap_or(0);
        let to_call = top - put[i];
        let can_raise = p[i].behind > to_call && someone_can_call(p, i);
        p[i].behind -= a.amount;
        if a.act.is_post() {
            put[i] += a.amount - a.dead;
            continue;
        }
        put[i] += a.amount;
        let me = &mut p[i];
        let raise = matches!(a.act, Act::Raise | Act::Bet);
        let call = a.act == Act::Call;
        let fold = a.act == Act::Fold;
        let can_raise = can_raise || raise;
        let pos = me.position;
        let first = !me.acted;
        me.acted = true;

        me.opp(Stat::Vpip.bit(), raise || call);
        if can_raise {
            me.opp(Stat::Pfr.bit(), raise);
        }
        if me.limped && level > 0 {
            me.limped = false;
            me.opp(Stat::LimpFold.bit(), fold);
        }
        match level {
            0 => {
                if first && limpers == 0 && pos != position::BB {
                    me.opp(Stat::Rfi.bit(), raise);
                    me.opp(Stat::Limp.bit(), call);
                    if matches!(pos, position::BTN | position::CO | position::SB) {
                        me.opp(Stat::Steal.bit(), raise);
                        open_is_steal = raise;
                    }
                }
                if first && limpers > 0 && can_raise {
                    me.opp(Stat::RaiseLimpers.bit(), raise);
                }
                me.limped |= call;
            }
            1 if opener != Some(i) => {
                me.opp(Stat::FoldToOpen.bit(), fold);
                if top <= 2 * h.bb {
                    me.opp(Stat::FoldToSmallOpen.bit(), fold);
                }
                me.opp(Stat::CallOpen.bit(), call);
                me.called_open |= call;
                if can_raise {
                    me.opp(Stat::ThreeBet.bit(), raise);
                    if callers > 0 {
                        me.opp(Stat::Squeeze.bit(), raise);
                    }
                }
                let vs_steal = match pos {
                    position::BB => Some((Stat::BbFoldToSteal, Stat::Bb3BetSteal)),
                    position::SB => Some((Stat::SbFoldToSteal, Stat::Sb3BetSteal)),
                    _ => None,
                };
                if let Some((f, r)) = vs_steal.filter(|_| open_is_steal && callers == 0) {
                    me.opp(f.bit(), fold);
                    if can_raise {
                        me.opp(r.bit(), raise);
                    }
                }
            }
            2 => {
                if opener == Some(i) {
                    me.opp(Stat::FoldTo3Bet.bit(), fold);
                    me.opp(Stat::Call3Bet.bit(), call);
                } else if !me.entered {
                    me.opp(Stat::ColdCall3Bet.bit(), call);
                    if can_raise {
                        me.opp(Stat::ColdFourBet.bit(), raise);
                    }
                }
                if squeezed && me.called_open {
                    me.called_open = false;
                    me.opp(Stat::FoldToSqueeze.bit(), fold);
                }
                if can_raise {
                    me.opp(Stat::FourBet.bit(), raise);
                }
            }
            3.. => {
                if three_bettor == Some(i) {
                    three_bettor = None;
                    me.opp(Stat::FoldTo4Bet.bit(), fold);
                }
                if level >= 4 && four_bettor == Some(i) {
                    four_bettor = None;
                    me.opp(Stat::FoldTo5Bet.bit(), fold);
                }
                if can_raise {
                    me.opp(Stat::FiveBet.bit(), raise);
                }
            }
            _ => {}
        }
        me.folded |= fold;
        me.entered |= raise || call;
        if (raise || call) && first_in.is_none() {
            first_in = Some(i);
        }
        if raise {
            level += 1;
            match level {
                1 => opener = Some(i),
                2 => {
                    three_bettor = Some(i);
                    squeezed = callers > 0;
                }
                3 => four_bettor = Some(i),
                _ => {}
            }
            callers = 0;
            last = Some(i);
        } else if call && level == 0 {
            limpers += 1;
        } else if call {
            callers += 1;
        }
    }
    Ctx { pf_aggressor: last, first_in, limped: level == 0, ..Ctx::default() }
}

/// Una calle después del flop. `ctx.cbettor` es quien puede hacer c-bet en ella: en el
/// flop, el agresor preflop; después, quien hizo c-bet y fue el último en apostar o
/// subir. Al acabar deja en `ctx` lo de la calle siguiente.
fn postflop(h: &Hand, p: &mut [P], street: Street, ctx: &mut Ctx, start: &mut usize) {
    let s = street as usize;
    let cbettor = ctx.cbettor;
    for q in p.iter_mut() {
        (q.acted, q.checked, q.bet_here, q.faced_raise, q.check_faced) =
            (false, false, false, false, false);
        if !q.folded {
            q.opp(on_street(Stat::SawFlop, s), true);
        }
    }
    // En posición: habla después que todos los que siguen en la mano (o que el otro).
    let mut lates = [0u8; 10];
    for (l, q) in lates.iter_mut().zip(p.iter()) {
        *l = position::late(q.position);
    }
    let late = |i: usize| lates[i];
    let cbettor_ip = cbettor.is_some_and(|c| {
        p.iter().enumerate().all(|(j, q)| j == c || q.folded || late(j) < late(c))
    });
    let mut pot: i64 = h.actions[..*start].iter().map(|a| a.amount).sum();
    let mut bets = 0;
    let (mut cbet_live, mut cbet_made, mut cbet_missed) = (false, false, false);
    // La c-bet del flop fue pequeña; la apuesta tras limp sigue sin subidas; tamaño de
    // la primera apuesta del river en % del bote.
    let (mut cbet_small, mut limp_bet_live, mut first_bet_pct) = (false, false, 0);
    let mut last = None;

    for a in h.actions[*start..].iter().take_while(|a| a.street == street) {
        *start += 1;
        let i = a.seat as usize;
        let can_raise = a.act == Act::Raise || (p[i].behind > 0 && someone_can_call(p, i));
        let cbettor_to_act =
            cbettor.is_some_and(|c| c != i && !p[c].folded && !p[c].acted && p[c].behind > 0);
        let ip_vs_cbettor = cbettor.is_some_and(|c| late(i) > late(c));
        let me = &mut p[i];
        me.behind -= a.amount;
        let (bet, raise, fold) = (a.act == Act::Bet, a.act == Act::Raise, a.act == Act::Fold);
        match a.act {
            Act::Bet | Act::Raise => me.count(AGGR_BETS[s - 1]),
            Act::Call => me.count(AGGR_CALLS[s - 1]),
            Act::Fold => me.count(AGGR_FOLD),
            _ => {}
        }

        if bets == 0 {
            if cbettor == Some(i) {
                me.opp(on_street(Stat::CbetFlop, s), bet);
                if s == 1 {
                    let side = if cbettor_ip { Stat::CbetFlopIp } else { Stat::CbetFlopOop };
                    me.opp(side.bit(), bet);
                    cbet_small = bet && a.amount * 100 <= SMALL_BET_PCT * pot;
                }
                (cbet_live, cbet_made, cbet_missed) = (bet, bet, !bet);
            } else if s == 1 && cbettor_to_act {
                me.opp(Stat::DonkFlop.bit(), bet);
            } else if cbet_missed && !me.acted && s <= 2 {
                let b = if s == 1 { Stat::BetMissedCbet } else { Stat::BetMissedCbetTurn };
                me.opp(b.bit(), bet);
            }
            if s == 2 && ctx.delayed == Some(i) {
                me.opp(Stat::DelayedCbet.bit(), bet);
            }
            if s == 3 && ctx.last_aggressor == Some(i) {
                me.opp(Stat::RiverBet.bit(), bet);
            }
            if s == 1 && ctx.limped && ctx.first_in == Some(i) {
                me.opp(Stat::LimpCbet.bit(), bet);
                limp_bet_live = bet;
            }
            if bet {
                first_bet_pct = if pot > 0 { a.amount * 100 / pot } else { 100 };
            }
        } else {
            if cbet_live {
                me.opp(on_street(Stat::FoldToCbetFlop, s), fold);
                if s == 1 {
                    let side = if ip_vs_cbettor {
                        Stat::FoldToCbetFlopIp
                    } else {
                        Stat::FoldToCbetFlopOop
                    };
                    me.opp(side.bit(), fold);
                    if cbet_small {
                        me.opp(Stat::FoldToSmallCbetFlop.bit(), fold);
                    }
                }
                if can_raise {
                    me.opp(on_street(Stat::RaiseCbetFlop, s), raise);
                }
            }
            if me.checked && can_raise {
                me.opp(on_street(Stat::CheckRaiseFlop, s), raise);
            }
            if limp_bet_live && bets == 1 {
                me.opp(Stat::FoldToLimpCbet.bit(), fold);
            }
            if s == 3 && bets == 1 {
                me.opp(Stat::FoldToRiverBet.bit(), fold);
                if first_bet_pct <= SMALL_BET_PCT {
                    me.opp(Stat::FoldToRiverSmallBet.bit(), fold);
                } else if first_bet_pct > 100 {
                    me.opp(Stat::FoldToRiverOverbet.bit(), fold);
                }
            }
            // Pasó y ahora tiene que responder a una apuesta.
            if me.checked && !me.check_faced {
                me.check_faced = true;
                let xf = match (s, cbettor == Some(i)) {
                    (1, true) => Some(Stat::CheckFoldFlopInit),
                    (2, true) => Some(Stat::CheckFoldTurnInit),
                    (1, false) if ctx.pf_aggressor != Some(i) => Some(Stat::CheckFoldFlop),
                    _ => None,
                };
                if let Some(x) = xf {
                    me.opp(x.bit(), fold);
                }
            }
            // Apostó (o subió) y le suben.
            if me.bet_here && !me.faced_raise {
                me.faced_raise = true;
                if s == 3 {
                    me.opp(Stat::FoldToRaiseRiver.bit(), fold);
                } else if cbettor == Some(i) && cbet_made {
                    let f =
                        if s == 1 { Stat::FoldToRaiseCbetFlop } else { Stat::FoldToRaiseCbetTurn };
                    me.opp(f.bit(), fold);
                }
            }
        }
        me.checked = a.act == Act::Check;
        me.acted = true;
        me.folded |= fold;
        if bet || raise {
            bets += 1;
            cbet_live &= !raise;
            limp_bet_live &= !raise;
            me.bet_here = true;
            if s == 3 {
                me.bet_river = true;
                me.raised_river |= raise;
            }
            last = Some(i);
        }
        pot += a.amount;
    }
    // Si le suben la c-bet pierde la iniciativa, salvo que vuelva a subir.
    ctx.cbettor = cbettor.filter(|_| cbet_made && last == cbettor);
    ctx.delayed = ctx.pf_aggressor.filter(|&a| s == 1 && bets == 0 && !p[a].folded);
    ctx.last_aggressor = last;
}
