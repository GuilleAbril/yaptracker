//! HUD: qué se enseña de cada jugador y con qué aspecto.
//!
//! Un HUD (`Layout`) es una rejilla de celdas; cada celda, una estadística con su nombre
//! corto, su color y lo que se espera de un jugador normal (de un % a otro). Las
//! estadísticas son las de `stats` o derivadas de ellas (`StatDef`): la misma en unas
//! posiciones y contra quien abrió desde otras («3-bet del botón contra el CO»). Todo se
//! guarda en `huds.json` y se cambia desde la aplicación; de serie viene el básico.
//!
//! Aquí se decide todo lo que no es pintar: el texto de cada número, su color y si la
//! muestra es todavía pequeña. El reproductor y el HUD de las mesas usan esto mismo, así
//! que se ven iguales.

use crate::hand::Site;
use crate::query::{Agg, SPOTS, spot};
use crate::stats::{ALL, Stat, position};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Un dato del HUD.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Hands,
    Stat(Stat),
    /// Factor de agresión postflop.
    Af,
    Bb100,
    /// El nick del jugador.
    Name,
    /// Una estadística derivada: su número en `Config::stats`.
    Derived(usize),
    /// Algo que ya no existe (una derivada borrada).
    Unknown,
}

/// Color de un número, de menos a más. Lo traduce a colores quien pinta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Tone {
    /// Sin valoración: manos, o estadísticas sin umbrales.
    Plain,
    /// Muy por debajo de lo normal (en VPIP: muy cerrado).
    Low,
    Normal,
    High,
    /// Muy por encima (en VPIP: muy suelto).
    VeryHigh,
}

/// Un dato ya preparado para pintar.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub value: Value,
    /// Lo que va delante en la línea: nada, «/» o « · ».
    pub before: &'static str,
    /// Nombre corto, para el desplegable.
    pub short: String,
    /// Qué es, en una frase (vacío en el nick).
    pub name: String,
    pub text: String,
    pub tone: Tone,
    /// Pocas ocasiones: el número aún no dice mucho.
    pub weak: bool,
    /// Veces que pudo hacerlo (o manos, para `Hands` y `Bb100`).
    pub count: u32,
    /// Veces que lo hizo; 0 si no es una estadística de porcentaje.
    pub done: u32,
    /// Color propio de la celda (0xRRGGBB); si no tiene, el de su tono.
    pub color: Option<u32>,
    /// Fuera de lo esperado: −1 por debajo, 1 por encima, 0 dentro (o sin saberlo).
    pub out: i8,
    /// Lo esperado de un jugador normal, en %.
    pub expected: Option<(f64, f64)>,
}

/// Un apartado del desplegable que sale al pulsar el HUD.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub title: String,
    pub items: Vec<Shown>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub lines: Vec<Vec<Shown>>,
    pub sections: Vec<Section>,
    /// Columnas alineadas, sin separadores (los HUD grandes); si no, líneas con «/».
    pub grid: bool,
    /// Veces el tamaño normal (`Layout::size`).
    pub size: f32,
    /// La nota del usuario sobre el jugador (vacía si no tiene). La pone la aplicación.
    pub note: String,
}

/// Una estadística derivada: la de base (`base`, clave de `Stat`) solo cuando el
/// jugador está en `positions` y quien abrió el bote en `vs` (vacías: cualquiera; en
/// `vs`, `position::NONE` es «nadie abrió»).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StatDef {
    pub id: String,
    pub name: String,
    pub short: String,
    pub base: String,
    #[serde(default)]
    pub positions: Vec<u8>,
    #[serde(default)]
    pub vs: Vec<u8>,
    /// De serie: se vuelve a añadir si falta.
    #[serde(default)]
    pub builtin: bool,
}

/// Una celda de un HUD.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    /// Clave de `Stat`, `id` de una `StatDef`, o `hands`, `af`, `bb100`, `name`.
    pub stat: String,
    /// Nombre corto; vacío: el de la estadística.
    #[serde(default)]
    pub label: String,
    /// `#rrggbb`; sin color, según el valor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Lo esperado de un jugador normal, en %.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lo: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hi: Option<f64>,
    /// Apartado en el desplegable y en el editor.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub id: String,
    pub name: String,
    /// Columnas alineadas, sin separadores.
    #[serde(default)]
    pub grid: bool,
    pub rows: Vec<Vec<Cell>>,
    /// Dónde van sus paneles al abrir una mesa o un reproductor: «asientos:sitio» (sitio
    /// contado desde el usuario, 0 abajo) -> cuánto se apartan de su sitio, en % del
    /// ancho y del alto de la mesa. Lo que se arrastra en una mesa no cambia esto.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub places: BTreeMap<String, [f32; 2]>,
    /// Tamaño de los paneles: 1 es el normal (ver `SIZES`).
    #[serde(default = "normal_size")]
    pub size: f32,
}

/// Tamaños que se pueden elegir para un HUD (veces el normal).
pub const SIZES: (f32, f32) = (0.6, 1.8);

fn normal_size() -> f32 {
    1.0
}

/// La clave de `Layout::places`.
pub fn place_key(max_seats: u8, slot: u8) -> String {
    format!("{max_seats}:{slot}")
}

impl Layout {
    /// Cuánto se aparta de su sitio el panel de `slot` en una mesa de `max_seats`.
    pub fn place(&self, max_seats: u8, slot: u8) -> (f32, f32) {
        self.places.get(&place_key(max_seats, slot)).map_or((0.0, 0.0), |p| (p[0], p[1]))
    }
}

/// Los HUD y las estadísticas derivadas (`huds.json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// El que se ve en las mesas y en el reproductor.
    pub active: String,
    pub layouts: Vec<Layout>,
    pub stats: Vec<StatDef>,
}

impl Default for Config {
    fn default() -> Self {
        Config { active: "basico".into(), layouts: default_layouts(), stats: builtin_stats() }
    }
}

const FILE: &str = "huds.json";

impl Config {
    /// Lo guardado en `dir`, o lo de serie. Las derivadas de serie que falten se añaden.
    pub fn load(dir: &Path) -> Config {
        let mut c: Config = std::fs::read(dir.join(FILE))
            .ok()
            .and_then(|b| {
                serde_json::from_slice(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)).ok()
            })
            .unwrap_or_default();
        c.complete();
        c
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let text = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        let tmp = dir.join("huds.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, dir.join(FILE))
    }

    /// Añade las derivadas de serie que falten y deja un HUD activo que exista.
    pub fn complete(&mut self) {
        for s in builtin_stats() {
            if !self.stats.iter().any(|x| x.id == s.id) {
                self.stats.push(s);
            }
        }
        if self.layouts.is_empty() {
            self.layouts = default_layouts();
        }
        if !self.layouts.iter().any(|l| l.id == self.active) {
            self.active = self.layouts[0].id.clone();
        }
    }

    pub fn active(&self) -> &Layout {
        self.layouts.iter().find(|l| l.id == self.active).unwrap_or(&self.layouts[0])
    }

    /// Qué es lo que pide una celda.
    pub fn value(&self, key: &str) -> Value {
        match key {
            "hands" => Value::Hands,
            "af" => Value::Af,
            "bb100" => Value::Bb100,
            "name" => Value::Name,
            _ => Stat::from_key(key).map(Value::Stat).unwrap_or_else(|| {
                self.stats.iter().position(|s| s.id == key).map_or(Value::Unknown, Value::Derived)
            }),
        }
    }

    /// Nombre corto de un dato.
    pub fn short(&self, v: Value) -> String {
        match v {
            Value::Derived(i) => self.stats[i].short.clone(),
            v => short(v).into(),
        }
    }

    /// Qué es un dato, en una frase.
    pub fn describe(&self, v: Value) -> String {
        match v {
            Value::Derived(i) => self.stats[i].name.clone(),
            Value::Stat(s) => s.label().into(),
            Value::Hands => "Manos jugadas".into(),
            Value::Af => "Agresión postflop: apuestas y subidas por cada igualada".into(),
            Value::Bb100 => "Ganancia en ciegas grandes por cada 100 manos".into(),
            Value::Name | Value::Unknown => String::new(),
        }
    }

    /// El HUD activo de un jugador. `spots`: sus totales de `query::by_spot`.
    pub fn panel(&self, spots: &[Agg], name: &str) -> Panel {
        self.panel_of(self.active(), spots, name)
    }

    pub fn panel_of(&self, layout: &Layout, spots: &[Agg], name: &str) -> Panel {
        let total = spots.iter().fold(Agg::default(), |mut a, s| {
            a.merge(s);
            a
        });
        let sums = Sums { spots, total: &total, cfg: self, name };
        let lines = layout.rows.iter().map(|row| {
            row.iter()
                .enumerate()
                .map(|(i, c)| {
                    let v = self.value(&c.stat);
                    let before = match (layout.grid, i, v) {
                        (true, _, _) | (_, 0, _) => "",
                        (_, _, Value::Hands) => " · ",
                        _ => "/",
                    };
                    sums.show(c, v, before)
                })
                .collect()
        });
        let lines: Vec<Vec<Shown>> = lines.collect();
        let grouped = layout.rows.iter().flatten().any(|c| !c.group.is_empty());
        let sections = if grouped {
            let mut out: Vec<Section> = Vec::new();
            for (c, shown) in layout.rows.iter().flatten().zip(lines.iter().flatten()) {
                if shown.value == Value::Name {
                    continue;
                }
                let title = if c.group.is_empty() { "Otros" } else { &c.group };
                match out.iter_mut().find(|s| s.title == title) {
                    Some(s) => s.items.push(shown.clone()),
                    None => out.push(Section { title: title.into(), items: vec![shown.clone()] }),
                }
            }
            out
        } else {
            SECTIONS
                .iter()
                .map(|&(title, items)| Section {
                    title: title.into(),
                    items: items.iter().map(|&v| sums.show(&plain(v), v, "")).collect(),
                })
                .collect()
        };
        Panel {
            lines,
            sections,
            grid: layout.grid,
            size: layout.size.clamp(SIZES.0, SIZES.1),
            note: String::new(),
        }
    }
}

/// Celda sin nada propio: nombre, color y umbrales de serie.
fn plain(v: Value) -> Cell {
    let stat = match v {
        Value::Stat(s) => s.key(),
        Value::Hands => "hands",
        Value::Af => "af",
        Value::Bb100 => "bb100",
        _ => "name",
    };
    Cell {
        stat: stat.into(),
        label: String::new(),
        color: None,
        lo: None,
        hi: None,
        group: String::new(),
    }
}

/// Lo que hace falta para preparar las celdas de un jugador.
struct Sums<'a> {
    spots: &'a [Agg],
    total: &'a Agg,
    cfg: &'a Config,
    name: &'a str,
}

impl Sums<'_> {
    /// Ocasiones y veces de una estadística, solo en las posiciones de la derivada.
    fn derived(&self, d: &StatDef, s: Stat) -> (u32, u32) {
        if self.spots.len() < SPOTS {
            return (0, 0);
        }
        let (mut opps, mut acts) = (0, 0);
        for p in 0..position::COUNT as u8 {
            if !d.positions.is_empty() && !d.positions.contains(&p) {
                continue;
            }
            for o in 0..=position::NONE {
                if !d.vs.is_empty() && !d.vs.contains(&o) {
                    continue;
                }
                let a = &self.spots[spot(p, o)];
                opps += a.opps[s as usize];
                acts += a.acts[s as usize];
            }
        }
        (opps, acts)
    }

    fn show(&self, c: &Cell, v: Value, before: &'static str) -> Shown {
        let a = self.total;
        let expected = c.lo.zip(c.hi);
        let (text, tone, weak, count, done) = match v {
            Value::Hands => (compact(a.hands), Tone::Plain, false, a.hands, 0),
            Value::Name => (self.name.to_string(), Tone::Plain, false, 0, 0),
            Value::Unknown => ("?".into(), Tone::Plain, true, 0, 0),
            Value::Bb100 => {
                let x = a.bb100();
                let text = if x > 0.05 { format!("+{}", decimal(x, 1)) } else { decimal(x, 1) };
                (text.replace('-', "−"), Tone::Plain, a.hands < 1_000, a.hands, 0)
            }
            Value::Af => {
                let calls: u32 = a.calls.iter().sum();
                let bets: u32 = a.bets.iter().sum();
                match a.af() {
                    Some(x) => (
                        decimal(x, 1),
                        tone(v, x, expected),
                        calls + bets < MIN_OPPS * 2,
                        calls,
                        bets,
                    ),
                    None => ("–".into(), Tone::Plain, true, 0, bets),
                }
            }
            Value::Stat(_) | Value::Derived(_) => {
                let (s, (count, done)) = match v {
                    Value::Stat(s) => (s, (a.opps[s as usize], a.acts[s as usize])),
                    Value::Derived(i) => {
                        let d = &self.cfg.stats[i];
                        match Stat::from_key(&d.base) {
                            Some(s) => (s, self.derived(d, s)),
                            None => (Stat::Vpip, (0, 0)),
                        }
                    }
                    _ => unreachable!(),
                };
                let min = if per_hand(Value::Stat(s)) { MIN_HANDS } else { MIN_OPPS };
                if count == 0 {
                    ("–".into(), Tone::Plain, true, 0, 0)
                } else {
                    let x = 100.0 * done as f64 / count as f64;
                    // Una derivada sin umbrales propios no toma los de su base.
                    let tv = if matches!(v, Value::Derived(_)) { Value::Unknown } else { v };
                    (format!("{x:.0}"), tone(tv, x, expected), count < min, count, done)
                }
            }
        };
        let out = match (expected, &text) {
            (Some((lo, hi)), _) if count > 0 || done > 0 => {
                let x = if matches!(v, Value::Af) {
                    a.af().unwrap_or((lo + hi) / 2.0)
                } else {
                    100.0 * done as f64 / count.max(1) as f64
                };
                if x < lo {
                    -1
                } else if x > hi {
                    1
                } else {
                    0
                }
            }
            _ => 0,
        };
        let short = if c.label.is_empty() { self.cfg.short(v) } else { c.label.clone() };
        let name = self.cfg.describe(v);
        let color = c.color.as_deref().and_then(parse_color);
        Shown { value: v, before, short, name, text, tone, weak, count, done, color, out, expected }
    }
}

/// Columnas de las celdas de una fila de un HUD en rejilla de `cols` columnas: dónde
/// empieza cada una y cuántas ocupa. Si la fila tiene menos celdas, el nick se queda con
/// las que sobran y lo que va detrás se corre a la derecha (así no se pisan). Sin nick,
/// cada celda en la suya.
pub fn grid_columns(line: &[Shown], cols: usize) -> Vec<(usize, usize)> {
    let extra = cols.saturating_sub(line.len());
    let name = line.iter().position(|c| c.value == Value::Name);
    line.iter()
        .enumerate()
        .map(|(k, _)| match name {
            Some(n) if k == n => (k, 1 + extra),
            Some(n) if k > n => (k + extra, 1),
            _ => (k, 1),
        })
        .collect()
}

/// `#rrggbb` -> 0xRRGGBB.
pub fn parse_color(s: &str) -> Option<u32> {
    let hex = s.trim().strip_prefix('#')?;
    (hex.len() == 6).then(|| u32::from_str_radix(hex, 16).ok()).flatten()
}

/// Con menos ocasiones que estas el número se ve apagado.
const MIN_OPPS: u32 = 12;
/// Lo mismo para el VPIP, el PFR y el resto de lo que se mide en manos.
const MIN_HANDS: u32 = 30;

use Stat::*;
use Value::{Af, Bb100, Hands, Stat as S};

const SECTIONS: &[(&str, &[Value])] = &[
    (
        "Preflop",
        &[
            S(Vpip),
            S(Pfr),
            S(Rfi),
            S(Limp),
            S(Steal),
            S(CallOpen),
            S(ThreeBet),
            S(Squeeze),
            S(FoldTo3Bet),
            S(Call3Bet),
            S(FourBet),
            S(FoldTo4Bet),
            S(FiveBet),
        ],
    ),
    ("Ciegas", &[S(BbFoldToSteal), S(Bb3BetSteal), S(SbFoldToSteal), S(Sb3BetSteal)]),
    (
        "Flop",
        &[
            S(CbetFlop),
            S(FoldToCbetFlop),
            S(RaiseCbetFlop),
            S(CheckRaiseFlop),
            S(DonkFlop),
            S(BetMissedCbet),
        ],
    ),
    (
        "Turn y river",
        &[S(CbetTurn), S(FoldToCbetTurn), S(CbetRiver), S(FoldToCbetRiver), S(CheckRaiseTurn), Af],
    ),
    ("Showdown", &[S(SawFlop), S(Wtsd), S(Wsd), S(Wwsf), Bb100, Hands]),
];

/// Nombre corto de cada dato.
fn short(v: Value) -> &'static str {
    match v {
        Hands => "Manos",
        Af => "AF",
        Bb100 => "bb/100",
        Value::Name => "Nick",
        Value::Derived(_) | Value::Unknown => "?",
        S(s) => match s {
            Vpip => "VPIP",
            Pfr => "PFR",
            Rfi => "RFI",
            Limp => "Limp",
            Steal => "Robo",
            ThreeBet => "3-bet",
            CallOpen => "Iguala apertura",
            FoldToOpen => "F apertura",
            Squeeze => "Squeeze",
            FoldTo3Bet => "F 3-bet",
            Call3Bet => "Iguala 3-bet",
            FourBet => "4-bet",
            FoldTo4Bet => "F 4-bet",
            FiveBet => "5-bet",
            BbFoldToSteal => "BB F robo",
            Bb3BetSteal => "BB 3-bet robo",
            SbFoldToSteal => "SB F robo",
            Sb3BetSteal => "SB 3-bet robo",
            SawFlop => "Ve flop",
            SawTurn => "Ve turn",
            SawRiver => "Ve river",
            CbetFlop => "C-bet",
            CbetTurn => "C-bet turn",
            CbetRiver => "C-bet river",
            FoldToCbetFlop => "F c-bet",
            FoldToCbetTurn => "F c-bet turn",
            FoldToCbetRiver => "F c-bet river",
            RaiseCbetFlop => "Sube c-bet",
            RaiseCbetTurn => "Sube c-bet turn",
            RaiseCbetRiver => "Sube c-bet river",
            CheckRaiseFlop => "Check-raise",
            CheckRaiseTurn => "Check-raise turn",
            CheckRaiseRiver => "Check-raise river",
            DonkFlop => "Donk",
            BetMissedCbet => "Apuesta sin c-bet",
            Wtsd => "WTSD",
            Wsd => "W$SD",
            Wwsf => "WWSF",
            FoldTo5Bet => "F 5-bet",
            ColdFourBet => "Cold 4-bet",
            ColdCall3Bet => "CC 3-bet",
            FoldToSqueeze => "F squeeze",
            LimpFold => "Limp-fold",
            RaiseLimpers => "Sube limpers",
            FoldToSmallOpen => "F apertura 2bb",
            CbetFlopIp => "C-bet IP",
            CbetFlopOop => "C-bet OOP",
            FoldToCbetFlopIp => "F c-bet IP",
            FoldToCbetFlopOop => "F c-bet OOP",
            FoldToSmallCbetFlop => "F c-bet mini",
            FoldToRaiseCbetFlop => "F subida c-bet",
            FoldToRaiseCbetTurn => "F subida c-bet turn",
            CheckFoldFlop => "XF flop",
            CheckFoldFlopInit => "XF flop inic.",
            CheckFoldTurnInit => "XF turn inic.",
            BetMissedCbetTurn => "Apuesta sin c-bet turn",
            DelayedCbet => "C-bet retrasada",
            RiverBet => "Apuesta river",
            FoldToRiverBet => "F apuesta river",
            FoldToRiverSmallBet => "F apuesta mini river",
            FoldToRiverOverbet => "F sobreapuesta river",
            FoldToRaiseRiver => "F subida river",
            WsdBetRiver => "W$SD apostando river",
            WsdRaiseRiver => "W$SD subiendo river",
            LimpCbet => "Apuesta tras limp",
            FoldToLimpCbet => "F apuesta tras limp",
        },
    }
}

/// Nombre corto de una estadística de base (para el editor).
pub fn stat_short(s: Stat) -> &'static str {
    short(S(s))
}

/// Dónde empieza «normal», «alto» y «muy alto», pensado para cash 6-max de límites
/// bajos. Lo que no está aquí sale sin color.
fn limits(v: Value) -> Option<[f64; 3]> {
    Some(match v {
        S(Vpip) => [17.0, 27.0, 37.0],
        S(Pfr) => [12.0, 20.0, 28.0],
        S(Rfi) => [15.0, 24.0, 33.0],
        S(ThreeBet) => [4.0, 8.0, 12.0],
        S(FourBet) => [5.0, 12.0, 20.0],
        S(Steal) => [25.0, 37.0, 50.0],
        S(FoldTo3Bet) => [42.0, 58.0, 70.0],
        S(CbetFlop) => [45.0, 60.0, 75.0],
        S(CbetTurn) => [35.0, 50.0, 65.0],
        S(FoldToCbetFlop) => [35.0, 48.0, 62.0],
        S(FoldToCbetTurn) => [35.0, 48.0, 62.0],
        S(BbFoldToSteal) => [45.0, 60.0, 75.0],
        S(Wtsd) => [22.0, 27.0, 33.0],
        S(Wsd) => [45.0, 51.0, 57.0],
        S(Wwsf) => [40.0, 46.0, 52.0],
        Af => [1.5, 2.5, 3.5],
        _ => return None,
    })
}

/// Con lo esperado de la celda: por debajo, dentro o por encima. Si no, los umbrales de
/// serie.
fn tone(v: Value, x: f64, expected: Option<(f64, f64)>) -> Tone {
    if let Some((lo, hi)) = expected {
        return if x < lo {
            Tone::Low
        } else if x > hi {
            Tone::VeryHigh
        } else {
            Tone::Normal
        };
    }
    match limits(v) {
        None => Tone::Plain,
        Some([a, _, _]) if x < a => Tone::Low,
        Some([_, b, _]) if x < b => Tone::Normal,
        Some([_, _, c]) if x < c => Tone::High,
        Some(_) => Tone::VeryHigh,
    }
}

/// Las estadísticas que se cuentan por mano: su muestra es el número de manos.
fn per_hand(v: Value) -> bool {
    matches!(v, S(Vpip) | S(Pfr))
}

/// Número con coma decimal, como se escribe en español.
fn decimal(x: f64, digits: usize) -> String {
    format!("{x:.digits$}").replace('.', ",")
}

/// Manos en poco espacio: 980, «1,2k», «12k», «1,2M».
pub fn compact(n: u32) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..10_000 => format!("{}k", decimal(f64::from(n / 100) / 10.0, 1)),
        10_000..1_000_000 => format!("{}k", n / 1_000),
        _ => format!("{}M", decimal(f64::from(n / 100_000) / 10.0, 1)),
    }
}

/// Prepara un dato con los umbrales de serie. Sin ocasiones sale «–».
pub fn show(a: &Agg, v: Value, before: &'static str) -> Shown {
    let cfg = Config { active: String::new(), layouts: Vec::new(), stats: Vec::new() };
    let sums = Sums { spots: &[], total: a, cfg: &cfg, name: "" };
    sums.show(&plain(v), v, before)
}

/// El HUD básico de un jugador con estas manos (para quien solo tiene el total).
pub fn panel(a: &Agg) -> Panel {
    let cfg = Config::default();
    let layout = cfg.layouts.iter().find(|l| l.id == "basico").expect("HUD básico");
    let mut spots = vec![Agg::default(); SPOTS];
    spots[0] = a.clone();
    cfg.panel_of(layout, &spots, "")
}

/// Todas las estadísticas de base, para el editor: clave, nombre y nombre corto.
pub fn catalog() -> Vec<(&'static str, &'static str, &'static str)> {
    ALL.iter().map(|&s| (s.key(), s.label(), stat_short(s))).collect()
}

// --- Lo que viene de serie ---------------------------------------------------------

const EP: &[u8] = &[3, 4, 5, 6, 7];
const EP_MP: &[u8] = &[2, 3, 4, 5, 6, 7];
const EP_MP_CO: &[u8] = &[1, 2, 3, 4, 5, 6, 7];
const BTN: u8 = position::BTN;
const CO: u8 = position::CO;
const SB: u8 = position::SB;
const BB: u8 = position::BB;

/// Las derivadas de serie: las que usan los HUD por niveles.
fn builtin_stats() -> Vec<StatDef> {
    let d = |id: &str, short: &str, name: &str, base: &str, positions: &[u8], vs: &[u8]| StatDef {
        id: id.into(),
        name: name.into(),
        short: short.into(),
        base: base.into(),
        positions: positions.to_vec(),
        vs: vs.to_vec(),
        builtin: true,
    };
    vec![
        d("or_ep", "OR EP", "Abre subiendo desde EP", "rfi", EP, &[]),
        d("or_mp", "OR MP", "Abre subiendo desde MP", "rfi", &[2], &[]),
        d("or_ep_mp", "OR EP/MP", "Abre subiendo desde EP o MP", "rfi", EP_MP, &[]),
        d("or_co", "OR CO", "Abre subiendo desde el CO", "rfi", &[CO], &[]),
        d("or_btn", "OR BT", "Abre subiendo desde el botón", "rfi", &[BTN], &[]),
        d("or_sb", "OR SB", "Abre subiendo desde la SB", "rfi", &[SB], &[]),
        d(
            "f3b_ep_mp_co",
            "F3B EP/MP/CO",
            "Se retira ante 3-bet tras abrir desde EP, MP o CO",
            "fold_3bet",
            EP_MP_CO,
            &[],
        ),
        d(
            "f3b_btn",
            "F3B BT",
            "Se retira ante 3-bet tras abrir desde el botón",
            "fold_3bet",
            &[BTN],
            &[],
        ),
        d(
            "f3b_sb",
            "F3B SB",
            "Se retira ante 3-bet tras abrir desde la SB",
            "fold_3bet",
            &[SB],
            &[],
        ),
        d(
            "cc_btn_vs_co",
            "CC BT vs CO",
            "Iguala en el botón la apertura del CO",
            "call_open",
            &[BTN],
            &[CO],
        ),
        d("3b_btn_vs_co", "3B BT vs CO", "3-bet en el botón contra el CO", "3bet", &[BTN], &[CO]),
        d(
            "fsqz_btn",
            "F SQZ C",
            "Se retira ante squeeze tras igualar en el botón",
            "fold_squeeze",
            &[BTN],
            &[],
        ),
        d(
            "f4b_btn_no_steal",
            "F4B NO STEAL",
            "Se retira ante 4-bet tras 3-bet en el botón contra EP o MP",
            "fold_4bet",
            &[BTN],
            EP_MP,
        ),
        d(
            "fold_sb_vs_btn",
            "FOLD SB vs BT",
            "Se retira en la SB ante apertura del botón",
            "fold_open",
            &[SB],
            &[BTN],
        ),
        d("3b_sb_vs_btn", "3B SB vs BT", "3-bet en la SB contra el botón", "3bet", &[SB], &[BTN]),
        d(
            "f4b_sb_vs_btn",
            "F4B SB vs BT",
            "Se retira ante 4-bet tras 3-bet en la SB contra el botón",
            "fold_4bet",
            &[SB],
            &[BTN],
        ),
        d(
            "fold_bb_vs_btn",
            "FOLD BB vs BT",
            "Se retira en la BB ante apertura del botón",
            "fold_open",
            &[BB],
            &[BTN],
        ),
        d("3b_bb_vs_btn", "3B BB vs BT", "3-bet en la BB contra el botón", "3bet", &[BB], &[BTN]),
        d(
            "fold_bb_vs_sb",
            "FOLD BB vs SB",
            "Se retira en la BB ante apertura de la SB",
            "fold_open",
            &[BB],
            &[SB],
        ),
        d(
            "fold_bb_vs_sb_2bb",
            "FOLD BB vs SB 2bb",
            "Se retira en la BB ante apertura de la SB de 2 bb o menos",
            "fold_open_2bb",
            &[BB],
            &[SB],
        ),
        d("3b_bb_vs_sb", "3B BB vs SB", "3-bet en la BB contra la SB", "3bet", &[BB], &[SB]),
        d(
            "rol_bb_vs_sb",
            "ROL BB vs SB",
            "Sube en la BB al limp de la SB",
            "raise_limpers",
            &[BB],
            &[SB],
        ),
        d(
            "fold_lcb_bb",
            "FOLD LCB",
            "Se retira en la BB ante apuesta de la SB tras su limp",
            "fold_limp_cbet",
            &[BB],
            &[SB],
        ),
        d("sb_limp", "SB LIMP", "Limp desde la SB", "limp", &[SB], &[]),
        d("lf_sb", "LF SB", "Limp y se retira ante subida, en la SB", "limp_fold", &[SB], &[]),
        d("lcb_sb", "LCB SB", "Apuesta el flop tras limp en la SB", "limp_cbet", &[SB], &[]),
    ]
}

/// HUD de serie propios de quien compila (`local/huds.json`, fuera de git; el mismo formato
/// que `huds.json` en la carpeta de datos). Sin ese archivo solo viene el básico (lo
/// decide `build.rs`).
#[cfg(local_huds)]
const LOCAL_LAYOUTS: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/local/huds.json"));
#[cfg(not(local_huds))]
const LOCAL_LAYOUTS: &str = "[]";

fn default_layouts() -> Vec<Layout> {
    let basic = |s: &str| Cell {
        stat: s.into(),
        label: String::new(),
        color: None,
        lo: None,
        hi: None,
        group: String::new(),
    };
    let basico = Layout {
        id: "basico".into(),
        name: "Básico".into(),
        grid: false,
        rows: vec![
            ["vpip", "pfr", "3bet", "hands"].map(basic).to_vec(),
            ["steal", "fold_3bet", "cbet_f", "fold_cbet_f"].map(basic).to_vec(),
            ["wtsd", "wsd", "af"].map(basic).to_vec(),
        ],
        places: BTreeMap::new(),
        size: 1.0,
    };

    let mut all = vec![basico];
    all.extend(serde_json::from_str::<Vec<Layout>>(LOCAL_LAYOUTS).expect("local/huds.json"));
    all
}

/// Los números de asiento de una mesa en el orden en que están alrededor de ella (en el
/// sentido de las agujas del reloj). `used`: los que salen en la mano.
///
/// 888 numera sus mesas de 6 como si fueran de 10 y usa los asientos 1, 2, 4, 6, 7 y 9
/// (en 200.000 manos, el 3 y el 5 salen un centenar de veces). partypoker, del 1 al 6.
/// Si la mano trae un número que no encaja, se cuenta como una mesa de tantos asientos
/// como el número más alto.
pub fn ring(site: Site, max_seats: u8, used: &[u8]) -> Vec<u8> {
    let known: Vec<u8> = match (site, max_seats) {
        (Site::Pacific, 6) => vec![1, 2, 4, 6, 7, 9],
        _ => (1..=max_seats).collect(),
    };
    if used.iter().all(|n| known.contains(n)) {
        known
    } else {
        (1..=used.iter().copied().max().unwrap_or(0).max(max_seats)).collect()
    }
}

/// Sitio de un asiento contando desde el usuario (0) en el sentido de las agujas del
/// reloj, sobre `ring`.
pub fn slot(ring: &[u8], seat: u8, hero: u8) -> Option<u8> {
    let at = |n: u8| ring.iter().position(|&x| x == n);
    let (s, h) = (at(seat)?, at(hero)?);
    Some(((s + ring.len() - h) % ring.len()) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nick_con_las_columnas_que_sobran() {
        let cell = |value| Shown {
            text: String::new(),
            short: String::new(),
            name: String::new(),
            tone: Tone::Normal,
            weak: false,
            before: "",
            value,
            color: None,
            out: 0,
            expected: None,
            count: 0,
            done: 0,
        };
        let line = [cell(Value::Hands), cell(Value::Name), cell(Value::Hands)];
        assert_eq!(grid_columns(&line, 6), vec![(0, 1), (1, 4), (5, 1)]);
        assert_eq!(grid_columns(&line, 3), vec![(0, 1), (1, 1), (2, 1)]);
        assert_eq!(grid_columns(&line[..1], 4), vec![(0, 1)]);
    }

    #[test]
    fn asientos_alrededor_de_la_mesa() {
        let r = ring(Site::Pacific, 6, &[2, 4, 6, 7, 9]);
        assert_eq!(r, [1, 2, 4, 6, 7, 9]);
        // El usuario en el 7: el 9 es el siguiente y el 6, el último.
        assert_eq!(slot(&r, 7, 7), Some(0));
        assert_eq!(slot(&r, 9, 7), Some(1));
        assert_eq!(slot(&r, 1, 7), Some(2));
        assert_eq!(slot(&r, 6, 7), Some(5));
        // Un número que no encaja: mesa de tantos como el más alto.
        assert_eq!(ring(Site::Pacific, 6, &[1, 3, 5]).len(), 6);
        assert_eq!(ring(Site::Pacific, 6, &[1, 10]).len(), 10);
        assert_eq!(ring(Site::Party, 6, &[1, 2, 3]), [1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn manos_en_poco_espacio() {
        assert_eq!(compact(0), "0");
        assert_eq!(compact(999), "999");
        assert_eq!(compact(1_000), "1,0k");
        assert_eq!(compact(1_290), "1,2k");
        assert_eq!(compact(9_999), "9,9k");
        assert_eq!(compact(45_678), "45k");
        assert_eq!(compact(1_250_000), "1,2M");
    }

    #[test]
    fn porcentaje_color_y_muestra() {
        let mut a = Agg { hands: 200, ..Default::default() };
        a.opps[Vpip as usize] = 200;
        a.acts[Vpip as usize] = 50; // 25 %: normal
        a.opps[ThreeBet as usize] = 5;
        a.acts[ThreeBet as usize] = 1; // 20 % con 5 ocasiones: muy alto, pero poco fiable
        let v = show(&a, S(Vpip), "");
        assert_eq!((v.text.as_str(), v.tone, v.weak), ("25", Tone::Normal, false));
        let t = show(&a, S(ThreeBet), "/");
        assert_eq!(
            (t.text.as_str(), t.tone, t.weak, t.count, t.done),
            ("20", Tone::VeryHigh, true, 5, 1)
        );
        let n = show(&a, S(Squeeze), "/");
        assert_eq!((n.text.as_str(), n.weak), ("–", true));
    }

    #[test]
    fn lineas_y_separadores() {
        let p = panel(&Agg { hands: 1_500, ..Default::default() });
        let first: String = p.lines[0].iter().map(|s| format!("{}{}", s.before, s.text)).collect();
        assert_eq!(first, "–/–/– · 1,5k");
        // El desplegable no repite nada dentro de un mismo apartado.
        for s in &p.sections {
            for (i, x) in s.items.iter().enumerate() {
                assert!(s.items[..i].iter().all(|y| y.value != x.value), "{} repetido", x.short);
            }
        }
        // Toda estadística tiene nombre corto.
        assert!(ALL.iter().all(|&s| !short(S(s)).is_empty()));
    }

    #[test]
    fn huds_de_serie_sin_celdas_rotas() {
        let cfg = Config::default();
        for l in &cfg.layouts {
            for c in l.rows.iter().flatten() {
                assert_ne!(cfg.value(&c.stat), Value::Unknown, "{}: {}", l.name, c.stat);
                if let Some(col) = &c.color {
                    assert!(parse_color(col).is_some(), "{col}");
                }
            }
        }
        for s in &cfg.stats {
            assert!(Stat::from_key(&s.base).is_some(), "{}: {}", s.id, s.base);
        }
        // Las ids no se repiten.
        let mut ids: Vec<&str> = cfg.stats.iter().map(|s| s.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), cfg.stats.len());
    }

    #[test]
    fn derivada_por_posicion_y_quien_abre() {
        let cfg = Config::default();
        let cell = |stat: &str| Cell {
            stat: stat.into(),
            label: String::new(),
            color: Some("#ffffff".into()),
            lo: Some(9.0),
            hi: Some(12.0),
            group: String::new(),
        };
        let mut spots = vec![Agg::default(); SPOTS];
        // En el botón contra el CO: 10 ocasiones de 3-bet, 3 hechas. Contra MP, 10 y 0.
        spots[spot(BTN, CO)].opps[ThreeBet as usize] = 10;
        spots[spot(BTN, CO)].acts[ThreeBet as usize] = 3;
        spots[spot(BTN, 2)].opps[ThreeBet as usize] = 10;
        let layout = Layout {
            id: "t".into(),
            name: "t".into(),
            grid: true,
            rows: vec![vec![cell("3b_btn_vs_co"), cell("3bet")]],
            places: BTreeMap::new(),
            size: 1.0,
        };
        let p = cfg.panel_of(&layout, &spots, "Pepe");
        assert_eq!(p.lines[0][0].text, "30");
        assert_eq!(p.lines[0][0].out, 1);
        assert_eq!(p.lines[0][1].text, "15");
        assert_eq!(p.lines[0][0].short, "3B BT vs CO");
    }
}
