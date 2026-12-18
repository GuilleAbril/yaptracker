//! Lo que viaja entre la interfaz y el motor.

use serde::{Deserialize, Serialize};
use yap_core::hud::{Panel, Shown};
use yap_core::query::{self, Agg, Filter, Spot};
use yap_core::stats::ALL;
use yap_core::store::{Db, KIND_SNAP, KIND_TOURNEY};

/// El filtro tal como lo manda la interfaz: las listas vacías son «cualquiera».
#[derive(Deserialize)]
#[serde(default)]
pub struct FilterDto {
    /// `None` es el propio usuario, en todas sus salas.
    players: Option<Vec<u32>>,
    from: u32,
    to: u32,
    game: Game,
    site: Option<u8>,
    limits: Vec<u32>,
    positions: Vec<u8>,
    sizes: Vec<u8>,
    /// Números de estadística que el jugador hizo en la mano.
    did: Vec<u8>,
    /// Las que pudo hacer y no hizo.
    did_not: Vec<u8>,
    /// Las que hizo en unas posiciones y contra quien abrió (derivadas de los HUD).
    did_at: Vec<SpotDto>,
    /// Solo las manos en que un rival cumple esto.
    villain: Option<VillainDto>,
}

/// Una estadística en unas posiciones y contra quien abrió desde otras (vacías:
/// cualquiera), como `hud::StatDef`.
#[derive(Deserialize, Clone)]
pub struct SpotDto {
    stat: u8,
    #[serde(default)]
    positions: Vec<u8>,
    #[serde(default)]
    vs: Vec<u8>,
}

/// Lo que tiene que cumplir algún rival de la mesa.
#[derive(Deserialize, Clone, Default)]
#[serde(default)]
pub struct VillainDto {
    /// Un rival concreto; si no, cualquiera.
    player: Option<u32>,
    positions: Vec<u8>,
    did: Vec<u8>,
    did_at: Vec<SpotDto>,
}

impl VillainDto {
    fn is_empty(&self) -> bool {
        self.player.is_none()
            && self.positions.is_empty()
            && self.did.is_empty()
            && self.did_at.is_empty()
    }
}

/// Máscara de bits de una lista de números (posiciones, tamaños de mesa); vacía es
/// «cualquiera».
fn mask(l: &[u8]) -> u16 {
    match l {
        [] => u16::MAX,
        l => l.iter().filter(|&&b| b < 16).fold(0, |m, b| m | 1 << b),
    }
}

/// Bits de unas estadísticas.
fn bits(l: &[u8]) -> u128 {
    l.iter().filter(|&&s| (s as usize) < ALL.len()).fold(0u128, |m, s| m | 1 << s)
}

fn spots(l: &[SpotDto]) -> Vec<Spot> {
    l.iter()
        .filter(|s| (s.stat as usize) < ALL.len())
        .map(|s| Spot { stat: 1 << s.stat, positions: mask(&s.positions), openers: mask(&s.vs) })
        .collect()
}

#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Game {
    Cash,
    Regular,
    Snap,
    Tourney,
}

impl Game {
    /// Bits de `HandRow::kind` que deben estar encendidos y apagados.
    pub fn kinds(self) -> (u8, u8) {
        match self {
            Game::Cash => (0, KIND_TOURNEY),
            Game::Regular => (0, KIND_TOURNEY | KIND_SNAP),
            Game::Snap => (KIND_SNAP, KIND_TOURNEY),
            Game::Tourney => (KIND_TOURNEY, 0),
        }
    }
}

impl Default for FilterDto {
    fn default() -> Self {
        FilterDto {
            players: None,
            from: 0,
            to: u32::MAX,
            game: Game::Cash,
            site: None,
            limits: vec![],
            positions: vec![],
            sizes: vec![],
            did: vec![],
            did_not: vec![],
            did_at: vec![],
            villain: None,
        }
    }
}

impl FilterDto {
    /// Filtro de uno o varios jugadores concretos.
    pub fn one(&self, db: &Db) -> Filter {
        // Un id que ya no exista (base de datos nueva) no debe tumbar la consulta.
        let known = |p: &u32| (*p as usize) < db.players.len();
        let players = match &self.players {
            Some(l) => l.iter().copied().filter(known).collect(),
            None => db.heroes(),
        };
        let mut f = Filter { players: Some(players), ..self.all() };
        // Lo del rival: las manos en que alguien que no es el jugador lo cumple.
        if let Some(v) = self.villain.as_ref().filter(|v| !v.is_empty()) {
            let them = Filter {
                players: v.player.map(|p| vec![p]),
                positions: mask(&v.positions),
                had: bits(&v.did),
                did: bits(&v.did),
                did_not: 0,
                spots: spots(&v.did_at),
                ..self.all()
            };
            let skip = f.players.clone().unwrap_or_default();
            f.hands = Some(std::sync::Arc::new(query::hands_where(db, &them, &skip)));
        }
        f
    }

    /// El mismo filtro sobre todos los jugadores, sin lo del rival.
    pub fn all(&self) -> Filter {
        let (kind_on, kind_off) = self.game.kinds();
        Filter {
            players: None,
            from: self.from,
            to: self.to,
            kind_on,
            kind_off,
            site: self.site,
            positions: mask(&self.positions),
            table_sizes: mask(&self.sizes),
            openers: u16::MAX,
            limits: self.limits.clone(),
            had: bits(&self.did) | bits(&self.did_not),
            did: bits(&self.did),
            did_not: bits(&self.did_not),
            spots: spots(&self.did_at),
            hands: None,
        }
    }
}

/// Un total. `opps` y `acts` van en el orden del catálogo de estadísticas.
#[derive(Serialize)]
pub struct AggDto {
    hands: u32,
    net: i64,
    bb: f64,
    bb100: f64,
    /// Lo mismo con los all-in repartidos por equity.
    ev: i64,
    ev_bb: f64,
    af: Option<f64>,
    opps: Vec<u32>,
    acts: Vec<u32>,
}

impl From<&Agg> for AggDto {
    fn from(a: &Agg) -> AggDto {
        AggDto {
            hands: a.hands,
            net: a.net,
            bb: a.milli_bb as f64 / 1000.0,
            bb100: a.bb100(),
            ev: a.ev,
            ev_bb: a.ev_milli_bb as f64 / 1000.0,
            af: a.af(),
            opps: a.opps.to_vec(),
            acts: a.acts.to_vec(),
        }
    }
}

/// Una fila de un desglose: `key` es el mes, la ciega grande, la posición…
#[derive(Serialize)]
pub struct Group {
    key: u32,
    #[serde(flatten)]
    agg: AggDto,
}

pub fn groups(list: impl IntoIterator<Item = (u32, Agg)>) -> Vec<Group> {
    let some = list.into_iter().filter(|(_, a)| a.hands > 0);
    some.map(|(key, a)| Group { key, agg: (&a).into() }).collect()
}

pub fn numbered(list: Vec<Agg>) -> Vec<Group> {
    groups(list.into_iter().enumerate().map(|(i, a)| (i as u32, a)))
}

#[derive(Serialize)]
pub struct CurveDto {
    hands: Vec<u32>,
    time: Vec<u32>,
    net: Vec<i64>,
    net_showdown: Vec<i64>,
    bb: Vec<f64>,
    bb_showdown: Vec<f64>,
    ev: Vec<i64>,
    bb_ev: Vec<f64>,
}

impl From<query::Curve> for CurveDto {
    fn from(c: query::Curve) -> CurveDto {
        let bb = |v: Vec<i64>| v.into_iter().map(|x| x as f64 / 1000.0).collect();
        CurveDto {
            hands: c.hands,
            time: c.time,
            net: c.net,
            net_showdown: c.net_showdown,
            bb: bb(c.bb),
            bb_showdown: bb(c.bb_showdown),
            ev: c.ev,
            bb_ev: bb(c.bb_ev),
        }
    }
}

/// Un dato del HUD, ya con su texto y su color (ver `yap_core::hud`).
#[derive(Serialize)]
pub struct HudCell {
    before: &'static str,
    short: String,
    /// Qué es, en una frase.
    name: String,
    text: String,
    /// 0 sin color; de 1 (muy bajo) a 4 (muy alto).
    tone: u8,
    weak: bool,
    count: u32,
    done: u32,
    /// `#rrggbb` propio de la celda, o nada (color según `tone`).
    color: Option<String>,
    /// Fuera de lo esperado: −1 por debajo, 1 por encima.
    out: i8,
    expected: Option<(f64, f64)>,
    /// `pct` (un porcentaje), `hands`, `name`, `af`, `bb100` o `unknown`.
    kind: &'static str,
}

impl From<&Shown> for HudCell {
    fn from(s: &Shown) -> HudCell {
        use yap_core::hud::Value;
        HudCell {
            before: s.before,
            short: s.short.clone(),
            name: s.name.clone(),
            text: s.text.clone(),
            tone: s.tone as u8,
            weak: s.weak,
            count: s.count,
            done: s.done,
            color: s.color.map(|c| format!("#{c:06x}")),
            out: s.out,
            expected: s.expected,
            kind: match s.value {
                Value::Stat(_) | Value::Derived(_) => "pct",
                Value::Hands => "hands",
                Value::Name => "name",
                Value::Af => "af",
                Value::Bb100 => "bb100",
                Value::Unknown => "unknown",
            },
        }
    }
}

#[derive(Serialize)]
pub struct HudDto {
    lines: Vec<Vec<HudCell>>,
    sections: Vec<(String, Vec<HudCell>)>,
    grid: bool,
    /// Veces el tamaño normal.
    size: f32,
    /// La nota del usuario sobre el jugador.
    note: String,
}

impl From<&Panel> for HudDto {
    fn from(p: &Panel) -> HudDto {
        let cells = |l: &[Shown]| l.iter().map(HudCell::from).collect();
        HudDto {
            lines: p.lines.iter().map(|l| cells(l)).collect(),
            sections: p.sections.iter().map(|s| (s.title.clone(), cells(&s.items))).collect(),
            grid: p.grid,
            size: p.size,
            note: p.note.clone(),
        }
    }
}
