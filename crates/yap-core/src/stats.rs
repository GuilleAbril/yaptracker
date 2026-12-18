//! Catálogo de estadísticas.
//!
//! Cada estadística es un bit. Por cada jugador y mano se guardan dos máscaras de
//! 128 bits: `opps` (tuvo la oportunidad) y `acts` (lo hizo). El porcentaje de
//! cualquier estadística, con cualquier filtro, es contar bits: nunca hay que
//! recalcular la base de datos para mostrar una distinta.
//!
//! Los números de bit se guardan en disco. Añadir estadísticas al final; si cambia
//! el significado de una existente, subir `store::FORMAT` para forzar reimportar.

macro_rules! stats {
    ($($id:ident $key:literal $label:literal;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        #[repr(u8)]
        pub enum Stat { $($id),* }
        pub const ALL: &[Stat] = &[$(Stat::$id),*];
        impl Stat {
            pub const fn bit(self) -> u128 { 1 << self as u8 }
            /// Nombre corto y estable, para filtros y configuración.
            pub fn key(self) -> &'static str { match self { $(Stat::$id => $key),* } }
            pub fn label(self) -> &'static str { match self { $(Stat::$id => $label),* } }
            pub fn from_key(k: &str) -> Option<Stat> { match k { $($key => Some(Stat::$id),)* _ => None } }
        }
    };
}

stats! {
    Vpip "vpip" "VPIP";
    Pfr "pfr" "PFR";
    Rfi "rfi" "Abre subiendo (RFI)";
    Limp "limp" "Open limp";
    Steal "steal" "Robo de ciegas";
    ThreeBet "3bet" "3-bet";
    CallOpen "call_open" "Iguala una apertura";
    FoldToOpen "fold_open" "Se retira ante apertura";
    Squeeze "squeeze" "Squeeze";
    FoldTo3Bet "fold_3bet" "Se retira ante 3-bet";
    Call3Bet "call_3bet" "Iguala un 3-bet";
    FourBet "4bet" "4-bet";
    FoldTo4Bet "fold_4bet" "Se retira ante 4-bet";
    FiveBet "5bet" "5-bet o más";
    BbFoldToSteal "bb_fold_steal" "BB se retira ante robo";
    Bb3BetSteal "bb_3bet_steal" "BB 3-bet ante robo";
    SbFoldToSteal "sb_fold_steal" "SB se retira ante robo";
    Sb3BetSteal "sb_3bet_steal" "SB 3-bet ante robo";
    SawFlop "saw_flop" "Ve el flop";
    SawTurn "saw_turn" "Ve el turn";
    SawRiver "saw_river" "Ve el river";
    CbetFlop "cbet_f" "C-bet flop";
    CbetTurn "cbet_t" "C-bet turn";
    CbetRiver "cbet_r" "C-bet river";
    FoldToCbetFlop "fold_cbet_f" "Se retira ante c-bet flop";
    FoldToCbetTurn "fold_cbet_t" "Se retira ante c-bet turn";
    FoldToCbetRiver "fold_cbet_r" "Se retira ante c-bet river";
    RaiseCbetFlop "raise_cbet_f" "Sube c-bet flop";
    RaiseCbetTurn "raise_cbet_t" "Sube c-bet turn";
    RaiseCbetRiver "raise_cbet_r" "Sube c-bet river";
    CheckRaiseFlop "xr_f" "Check-raise flop";
    CheckRaiseTurn "xr_t" "Check-raise turn";
    CheckRaiseRiver "xr_r" "Check-raise river";
    DonkFlop "donk_f" "Donk bet flop";
    BetMissedCbet "bet_missed_cbet" "Apuesta si no hay c-bet";
    Wtsd "wtsd" "Va al showdown (WTSD)";
    Wsd "wsd" "Gana en el showdown (W$SD)";
    Wwsf "wwsf" "Gana tras ver el flop (WWSF)";
    // Formato 4 (2026-12-16): las de los HUD por niveles.
    FoldTo5Bet "fold_5bet" "Se retira ante 5-bet";
    ColdFourBet "cold_4bet" "Cold 4-bet";
    ColdCall3Bet "cold_call_3bet" "Cold call a un 3-bet";
    FoldToSqueeze "fold_squeeze" "Se retira ante squeeze tras igualar";
    LimpFold "limp_fold" "Limp y se retira ante subida";
    RaiseLimpers "raise_limpers" "Sube a los limpers";
    FoldToSmallOpen "fold_open_2bb" "Se retira ante apertura de 2 bb o menos";
    CbetFlopIp "cbet_f_ip" "C-bet flop en posición";
    CbetFlopOop "cbet_f_oop" "C-bet flop fuera de posición";
    FoldToCbetFlopIp "fold_cbet_f_ip" "Se retira ante c-bet flop, en posición";
    FoldToCbetFlopOop "fold_cbet_f_oop" "Se retira ante c-bet flop, fuera de posición";
    FoldToSmallCbetFlop "fold_small_cbet_f" "Se retira ante c-bet flop pequeña";
    FoldToRaiseCbetFlop "fold_raise_cbet_f" "Se retira si le suben la c-bet flop";
    FoldToRaiseCbetTurn "fold_raise_cbet_t" "Se retira si le suben la c-bet turn";
    CheckFoldFlop "xf_f" "Pasa y se retira en el flop sin iniciativa";
    CheckFoldFlopInit "xf_f_init" "Pasa y se retira en el flop con iniciativa";
    CheckFoldTurnInit "xf_t_init" "Pasa y se retira en el turn con iniciativa";
    BetMissedCbetTurn "bet_missed_cbet_t" "Apuesta el turn si no hay c-bet";
    DelayedCbet "delayed_cbet" "C-bet retrasada";
    RiverBet "bet_r" "Apuesta el river con iniciativa";
    FoldToRiverBet "fold_bet_r" "Se retira ante apuesta en el river";
    FoldToRiverSmallBet "fold_small_bet_r" "Se retira ante apuesta pequeña en el river";
    FoldToRiverOverbet "fold_overbet_r" "Se retira ante sobreapuesta en el river";
    FoldToRaiseRiver "fold_raise_r" "Se retira si le suben en el river";
    WsdBetRiver "wsd_bet_r" "Gana el showdown tras apostar el river";
    WsdRaiseRiver "wsd_raise_r" "Gana el showdown tras subir en el river";
    LimpCbet "limp_cbet" "Apuesta el flop tras limp";
    FoldToLimpCbet "fold_limp_cbet" "Se retira ante apuesta tras limp";
}

const _: () = assert!(ALL.len() <= 128);

/// Bit de la versión de una estadística en otra calle (1 = flop, 2 = turn, 3 =
/// river). Vale para las que están declaradas arriba en grupos de tres calles.
pub(crate) const fn on_street(flop: Stat, street: usize) -> u128 {
    flop.bit() << (street - 1)
}

/// Posición en la mesa. Las que no son ciegas se cuentan desde el botón.
pub mod position {
    pub const BTN: u8 = 0;
    pub const CO: u8 = 1;
    pub const SB: u8 = 8;
    pub const BB: u8 = 9;
    pub const COUNT: usize = 10;

    /// Sin nadie que abra (todos se retiran hasta la ciega grande).
    pub const NONE: u8 = 10;

    const NAMES: [&str; COUNT] =
        ["BTN", "CO", "MP", "UTG", "UTG-1", "UTG-2", "UTG-3", "UTG-4", "SB", "BB"];

    pub fn name(p: u8) -> &'static str {
        NAMES.get(p as usize).copied().unwrap_or("?")
    }

    /// Orden de hablar después del flop: más es más tarde (el botón, el último).
    pub fn late(p: u8) -> u8 {
        match p {
            SB => 0,
            BB => 1,
            _ => 9 - p.min(7),
        }
    }
}
