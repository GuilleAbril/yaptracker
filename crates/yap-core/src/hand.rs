//! Modelo de una mano, común a todas las salas, y la contabilidad del bote.
//!
//! Los importes van en céntimos en cash y en fichas en torneos. `Action::amount`
//! es siempre lo que el jugador AÑADE con esa acción, no el total de la calle.

use crate::cards;
use arrayvec::ArrayVec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Site {
    Pacific = 1,
    Party = 2,
    PokerStars = 3,
    Winamax = 4,
}

impl Site {
    pub fn name(id: u8) -> &'static str {
        match id {
            1 => "888",
            2 => "partypoker",
            3 => "PokerStars",
            4 => "Winamax",
            _ => "?",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[repr(u8)]
pub enum Street {
    Preflop = 0,
    Flop = 1,
    Turn = 2,
    River = 3,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    PostSb,
    PostBb,
    /// Ciega de entrada: solo una parte cuenta como apuesta viva.
    PostDead,
    Ante,
    Fold,
    Check,
    Call,
    Bet,
    Raise,
}

impl Act {
    pub fn is_post(self) -> bool {
        matches!(self, Act::PostSb | Act::PostBb | Act::PostDead | Act::Ante)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Action {
    /// Índice en `Hand::seats`, no el número de asiento.
    pub seat: u8,
    pub act: Act,
    pub street: Street,
    pub amount: i64,
    /// Parte de `amount` que va al bote sin contar como apuesta (antes, ciega muerta).
    pub dead: i64,
    pub all_in: bool,
}

#[derive(Clone, Debug)]
pub struct Seat<'a> {
    pub no: u8,
    pub name: &'a [u8],
    pub stack: i64,
    /// Todo lo que ha puesto en el bote.
    pub put: i64,
    /// Parte de `put` que nadie igualó y la sala devuelve aparte.
    pub returned: i64,
    /// Lo que ha ganado del bote (sin `returned`, si la sala lo distingue).
    pub won: i64,
    /// Vendió su parte a la sala antes de acabar («cash out» de PokerStars): se lleva
    /// esto en vez de `won`, que sigue diciendo si ganó el bote.
    pub cashed: Option<i64>,
    pub cards: [u8; 2],
    pub folded: bool,
    /// Ha puesto ciega o ha actuado: si no, estaba sentado sin jugar la mano.
    pub active: bool,
    /// La sala ocultó su nombre (`Player3`) y no se ha podido averiguar.
    pub anon: bool,
    street_put: i64,
}

impl Seat<'_> {
    pub fn net(&self) -> i64 {
        self.cashed.unwrap_or(self.won) + self.returned - self.put
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum HandError {
    /// Texto que no es una mano o cabecera desconocida.
    BadHeader,
    /// Variante que todavía no se soporta (no es Hold'em sin límite).
    Unsupported,
    /// Falta el final: la mano se cortó o el archivo aún se está escribiendo.
    Incomplete,
    /// La sala canceló la mano; nadie gana ni pierde.
    Aborted,
    /// Una acción de alguien que no está en la mesa.
    UnknownPlayer,
    /// Las cuentas no cuadran: se ha cobrado más de lo que había en el bote.
    Unbalanced,
    /// Alguien ha puesto más fichas de las que tenía.
    Overspent,
}

impl HandError {
    /// Explicación para el usuario.
    pub fn label(self) -> &'static str {
        match self {
            HandError::BadHeader => "La sala no entregó la mano o no tiene un formato conocido",
            HandError::Unsupported => "No es Hold'em sin límite",
            HandError::Incomplete => "Mano cortada",
            HandError::Aborted => "Cancelada por la sala: nadie gana ni pierde",
            HandError::UnknownPlayer => "Actúa alguien que no está en la mesa",
            HandError::Unbalanced => "Las cuentas del bote no cuadran",
            HandError::Overspent => "Alguien apuesta más de lo que tiene",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Hand<'a> {
    pub site: Site,
    pub game_no: u64,
    /// Segundos desde 1970 en la hora local que escribe la sala.
    pub time: u32,
    pub snap: bool,
    pub tourney: bool,
    pub sb: i64,
    pub bb: i64,
    pub button: u8,
    pub max_seats: u8,
    pub table: &'a [u8],
    pub seats: ArrayVec<Seat<'a>, 10>,
    pub actions: Vec<Action>,
    pub board: [u8; 5],
    pub hero: Option<u8>,
    pub street: Street,
    pub runouts: u8,
    pub rake: i64,
    /// Dinero que pone la sala en el bote (Winamax Escape).
    pub bonus: i64,
    pub showdown: bool,
    last_actor: u8,
}

impl<'a> Hand<'a> {
    pub fn new(site: Site, game_no: u64) -> Self {
        Hand {
            site,
            game_no,
            time: 0,
            snap: false,
            tourney: false,
            sb: 0,
            bb: 0,
            button: 0,
            max_seats: 0,
            table: b"",
            seats: ArrayVec::new(),
            actions: Vec::with_capacity(24),
            board: [cards::NONE; 5],
            hero: None,
            street: Street::Preflop,
            runouts: 1,
            rake: 0,
            bonus: 0,
            showdown: false,
            last_actor: 0,
        }
    }

    pub fn add_seat(&mut self, no: u8, name: &'a [u8], stack: i64) -> Result<(), HandError> {
        self.seats
            .try_push(Seat {
                no,
                name,
                stack,
                put: 0,
                returned: 0,
                won: 0,
                cashed: None,
                cards: [cards::NONE; 2],
                folded: false,
                active: false,
                anon: false,
                street_put: 0,
            })
            .map_err(|_| HandError::BadHeader)
    }

    /// Busca al jugador con el que empieza la línea y devuelve `(índice, resto)`.
    /// Los nombres pueden llevar espacios, así que gana el más largo que encaje.
    pub fn actor<'l>(&self, line: &'l [u8]) -> Option<(usize, &'l [u8])> {
        self.actor_before(line, b" ")
    }

    /// Como `actor`, con lo que debe haber justo detrás del nombre (`: ` en PokerStars).
    pub fn actor_before<'l>(&self, line: &'l [u8], sep: &[u8]) -> Option<(usize, &'l [u8])> {
        let mut best: Option<usize> = None;
        for (i, s) in self.seats.iter().enumerate() {
            let n = s.name.len();
            if line.get(n..).is_some_and(|rest| rest.starts_with(sep))
                && line.starts_with(s.name)
                && best.is_none_or(|b| self.seats[b].name.len() < n)
            {
                best = Some(i);
            }
        }
        best.map(|i| (i, &line[self.seats[i].name.len() + sep.len()..]))
    }

    /// Anota las dos cartas que enseña un jugador. Si solo enseña una, no se sabe su mano.
    pub fn show(&mut self, seat: usize, text: &[u8]) {
        let mut c = [cards::NONE; 2];
        if cards::parse_cards(cards::ENGLISH, text, &mut c) == 2 {
            self.seats[seat].cards = c;
        }
    }

    /// partypoker a veces escribe `Player3` en la lista de asientos y el nombre real
    /// en las acciones. Como se actúa por orden, el nombre nuevo es del siguiente
    /// asiento oculto que siga en la mano.
    pub fn reveal(&mut self, name: &'a [u8]) -> Option<usize> {
        let from = self.seats.get(self.last_actor as usize)?.no;
        let next = (0..self.seats.len())
            .filter(|&i| {
                let s = &self.seats[i];
                !s.folded && s.stack > 0 && is_placeholder(s)
            })
            .min_by_key(|&i| (self.seats[i].no + 32 - from - 1) % 32)?;
        self.seats[next].name = name;
        Some(next)
    }

    /// Lo que lleva puesto un jugador en esta calle, sin lo muerto.
    pub fn street_put(&self, seat: usize) -> i64 {
        self.seats[seat].street_put
    }

    /// Lo que más ha puesto alguien en esta calle.
    pub fn to_match(&self) -> i64 {
        self.seats.iter().map(|s| s.street_put).max().unwrap_or(0)
    }

    /// Se reparten las cartas. Quien se haya retirado antes estaba ausente: la sala
    /// escribe `folds` al llegarle el turno de poner la ciega, pero no juega la mano.
    pub fn deal(&mut self) {
        for a in self.actions.iter().filter(|a| a.act == Act::Fold) {
            self.seats[a.seat as usize].active = false;
        }
        self.actions.retain(|a| a.act != Act::Fold);
    }

    /// Anota una acción. `dead` es la parte de `amount` que no cuenta como apuesta.
    pub fn act(&mut self, seat: usize, act: Act, amount: i64, dead: i64) {
        // A un ausente a veces se le vuelve a retirar a mitad de la mano.
        if act == Act::Fold && self.seats[seat].folded {
            return;
        }
        // partypoker escribe `bets` si solo hay apostada una ciega o un resto mínimo.
        let act = if act == Act::Bet && self.to_match() > 0 { Act::Raise } else { act };
        let s = &mut self.seats[seat];
        s.put += amount;
        s.street_put += amount - dead;
        s.active = true;
        s.folded |= act == Act::Fold;
        let all_in = s.put >= s.stack;
        // Quien pone ciega de entrada no mueve el turno: se habla tras la ciega grande.
        let extra_post = act == Act::PostDead
            || act == Act::PostBb && self.actions.iter().any(|a| a.act == Act::PostBb);
        if !extra_post {
            self.last_actor = seat as u8;
        }
        let seat = seat as u8;
        self.actions.push(Action { seat, act, street: self.street, amount, dead, all_in });
    }

    /// Acción "all-in" genérica: según lo que hubiera puesto es apuesta, subida o igualar.
    pub fn act_all_in(&mut self, seat: usize, amount: i64) {
        let top = self.to_match();
        let total = self.seats[seat].street_put + amount;
        let act = match (total > top, top) {
            (true, 0) => Act::Bet,
            (true, _) => Act::Raise,
            (false, _) => Act::Call,
        };
        self.act(seat, act, amount, 0);
    }

    pub fn next_street(&mut self, street: Street) {
        if street > self.street {
            self.close_street();
            self.street = street;
        }
    }

    /// Devuelve la parte de la mayor apuesta que nadie igualó.
    fn close_street(&mut self) {
        let (mut top, mut second, mut who) = (0, 0, None);
        for (i, s) in self.seats.iter().enumerate() {
            if s.street_put > top {
                (second, top, who) = (top, s.street_put, Some(i));
            } else if s.street_put > second {
                second = s.street_put;
            }
        }
        if let Some(i) = who {
            self.seats[i].returned += top - second;
        }
        for s in &mut self.seats {
            s.street_put = 0;
        }
    }

    /// Cierra la mano con la comisión que escribe la sala, que tiene que cuadrar al
    /// céntimo. También dice si lo cobrado lleva dentro la apuesta que nadie igualó (en
    /// Winamax, siempre): entonces se aparta, para que `won` sea lo ganado de verdad. Si
    /// no, quien pierde un all-in con más fichas que el otro parecería haber ganado algo.
    pub fn finish_with_rake(&mut self, rake: i64) -> Result<(), HandError> {
        let (put, back, won) = self.close()?;
        let pot = put + self.bonus;
        if pot - back - won != rake {
            if pot - won != rake {
                return Err(HandError::Unbalanced);
            }
            for s in self.seats.iter_mut().filter(|s| s.returned > 0) {
                s.won = s
                    .won
                    .checked_sub(s.returned)
                    .filter(|w| *w >= 0)
                    .ok_or(HandError::Unbalanced)?;
            }
        }
        self.rake = rake;
        self.check_stacks()
    }

    /// Cierra la mano y comprueba las cuentas. `win_has_uncalled` indica que, si
    /// todos se retiran, la sala incluye en lo ganado la apuesta que nadie igualó.
    pub fn finish(&mut self, win_has_uncalled: bool) -> Result<(), HandError> {
        let (put, back, won) = self.close()?;
        // Con alguien all-in y el resto retirándose también se incluye, aunque haya
        // showdown. Entonces se nota porque se cobra más de lo que se disputaba.
        if win_has_uncalled && (!self.showdown || won > put - back) {
            for s in &mut self.seats {
                s.returned = 0;
            }
            self.rake = put - won;
        } else {
            self.rake = put - back - won;
        }
        if self.rake < 0 {
            return Err(HandError::Unbalanced);
        }
        self.check_stacks()
    }

    /// Cierra la última calle y suma lo puesto, lo devuelto y lo cobrado.
    fn close(&mut self) -> Result<(i64, i64, i64), HandError> {
        self.close_street();
        let hides = matches!(self.site, Site::Pacific | Site::Party);
        for s in &mut self.seats {
            s.anon = hides && is_placeholder(s);
            // Si nunca se supo quién era es que falta su línea, y solo puede ser retirarse.
            s.folded |= s.anon && s.won == 0;
            s.active |= s.won > 0;
        }
        self.showdown = self.seats.iter().filter(|s| s.active && !s.folded).count() > 1;
        let won: i64 = self.seats.iter().map(|s| s.won).sum();
        let put: i64 = self.seats.iter().map(|s| s.put).sum();
        let back: i64 = self.seats.iter().map(|s| s.returned).sum();
        if won == 0 {
            return Err(if put == back { HandError::Aborted } else { HandError::Incomplete });
        }
        Ok((put, back, won))
    }

    fn check_stacks(&self) -> Result<(), HandError> {
        if self.seats.iter().any(|s| s.put > s.stack) {
            return Err(HandError::Overspent);
        }
        Ok(())
    }
}

/// `Player3` sentado en el asiento 3.
fn is_placeholder(s: &Seat) -> bool {
    s.name.strip_prefix(b"Player").is_some_and(|d| {
        !d.is_empty()
            && d.len() <= 2
            && d.iter().all(u8::is_ascii_digit)
            && d.iter().fold(0u8, |n, c| n.wrapping_mul(10).wrapping_add(c - b'0')) == s.no
    })
}
