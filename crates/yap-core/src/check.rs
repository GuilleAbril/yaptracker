//! Comprobaciones sobre historiales reales, independientes de cómo se calculan las
//! cosas: reglas que el póker garantiza y que un error de lectura rompería.

use crate::hand::{Hand, Site, Street};
use crate::parse;

#[derive(Default, Debug)]
pub struct Checks {
    pub hands: usize,
    /// Mismo jugador en dos manos seguidas de la misma mesa.
    pub stacks: usize,
    pub stacks_equal: usize,
    /// Empieza con más de lo que tenía: ha recargado.
    pub stacks_topped_up: usize,
    /// Empieza con menos, que es imposible sin levantarse de la mesa.
    pub stacks_lost: usize,
    /// 888 no cobra comisión si no hay flop.
    pub no_flop: usize,
    pub no_flop_raked: usize,
    pub raked: usize,
    /// Comisión de más del 10 % en botes de 1 € o más: falta alguna línea.
    pub over_raked: usize,
    pub samples: Vec<String>,
}

impl Checks {
    pub fn merge(mut self, o: Checks) -> Checks {
        self.hands += o.hands;
        self.stacks += o.stacks;
        self.stacks_equal += o.stacks_equal;
        self.stacks_topped_up += o.stacks_topped_up;
        self.stacks_lost += o.stacks_lost;
        self.no_flop += o.no_flop;
        self.no_flop_raked += o.no_flop_raked;
        self.raked += o.raked;
        self.over_raked += o.over_raked;
        self.samples.extend(o.samples);
        self.samples.truncate(12);
        self
    }
}

/// Comprueba un archivo, donde las manos de una mesa van en orden.
pub fn check(text: &[u8]) -> Checks {
    let mut c = Checks::default();
    let mut last: Option<Hand> = None;
    for t in parse::split(text) {
        let Ok(h) = parse::parse(t) else {
            last = None; // sin esta mano no se puede comparar la siguiente
            continue;
        };
        c.hands += 1;
        let pot: i64 = h.seats.iter().map(|s| s.won).sum::<i64>() + h.rake;
        if h.site == Site::Pacific && !h.tourney && h.street == Street::Preflop {
            c.no_flop += 1;
            // Un all-in preflop sí reparte cartas, pero entonces hay flop.
            c.no_flop_raked += (h.rake != 0) as usize;
        } else if h.rake > 0 {
            c.raked += 1;
            // En botes de céntimos el redondeo dispara el porcentaje.
            if pot >= 100 && h.rake * 10 > pot && !h.tourney {
                c.over_raked += 1;
                if c.samples.len() < 2 {
                    c.samples.push(format!("mano {}: comisión {} de {pot}", h.game_no, h.rake));
                }
            }
        }
        // En Snap se cambia de mesa en cada mano, así que no hay continuidad.
        if let Some(p) = last.as_ref().filter(|p| {
            !h.snap && !h.tourney && p.table == h.table && h.time - p.time.min(h.time) < 180
        }) {
            for s in p.seats.iter().filter(|s| s.active) {
                let same = |n: &&crate::hand::Seat| n.name == s.name && n.no == s.no;
                let Some(n) = h.seats.iter().find(same) else { continue };
                c.stacks += 1;
                match n.stack.cmp(&(s.stack + s.net())) {
                    std::cmp::Ordering::Equal => c.stacks_equal += 1,
                    std::cmp::Ordering::Greater => c.stacks_topped_up += 1,
                    std::cmp::Ordering::Less => {
                        c.stacks_lost += 1;
                        if c.samples.len() < 2 {
                            c.samples.push(format!(
                                "mano {} -> {}: asiento {} debería tener {} y tiene {}",
                                p.game_no,
                                h.game_no,
                                s.no,
                                s.stack + s.net(),
                                n.stack
                            ));
                        }
                    }
                }
            }
        }
        last = Some(h);
    }
    c
}
