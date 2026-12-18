// Las jugadas por las que se puede filtrar: las estadísticas de base y las derivadas de
// los HUD (una de base en unas posiciones y contra quien abrió desde otras). Cada una se
// nombra con su abreviatura de los HUD; la descripción sale al pasar el ratón.

import { state } from './store.js';

/** Apartados de la lista, en orden; lo que no esté aquí va a «Otras». */
const GROUPS = [
  ['Antes del flop', ['vpip', 'pfr', 'rfi', 'steal', 'limp', 'limp_fold', 'raise_limpers', 'call_open', 'fold_open',
    'fold_open_2bb', '3bet', 'squeeze', 'fold_squeeze', 'cold_call_3bet', 'cold_4bet']],
  ['Ante resubidas', ['fold_3bet', 'call_3bet', '4bet', 'fold_4bet', '5bet', 'fold_5bet']],
  ['Ciegas', ['bb_fold_steal', 'bb_3bet_steal', 'sb_fold_steal', 'sb_3bet_steal']],
  ['Flop', ['saw_flop', 'cbet_f', 'cbet_f_ip', 'cbet_f_oop', 'fold_cbet_f', 'fold_cbet_f_ip', 'fold_cbet_f_oop',
    'fold_small_cbet_f', 'raise_cbet_f', 'fold_raise_cbet_f', 'xr_f', 'donk_f', 'bet_missed_cbet', 'xf_f', 'xf_f_init',
    'limp_cbet', 'fold_limp_cbet']],
  ['Turn', ['saw_turn', 'cbet_t', 'fold_cbet_t', 'raise_cbet_t', 'fold_raise_cbet_t', 'xr_t', 'bet_missed_cbet_t',
    'delayed_cbet', 'xf_t_init']],
  ['River', ['saw_river', 'cbet_r', 'fold_cbet_r', 'raise_cbet_r', 'xr_r', 'bet_r', 'fold_bet_r', 'fold_small_bet_r',
    'fold_overbet_r', 'fold_raise_r']],
  ['Showdown', ['wtsd', 'wsd', 'wwsf', 'wsd_bet_r', 'wsd_raise_r']],
];
const DERIVED = 'Por posición (de los HUD)';

let built = null;
let from = null;

/**
 * Todas las jugadas: `{ key, short, name, group, stat, positions, vs }`. `stat` es el
 * número de la estadística de base; `positions` y `vs`, vacías en las de base.
 * Sin repetidas: una derivada que pide lo mismo que otra (o que una de base) se quita.
 */
export function plays() {
  const boot = state.boot;
  if (built && from === boot) return built;
  const index = new Map(boot.stats.map(([k], i) => [k, i]));
  const where = new Map(GROUPS.flatMap(([g, keys]) => keys.map((k, i) => [k, [g, i]])));
  const base = boot.stats.map(([key, name, short], stat) => ({
    key, name, short, stat, positions: [], vs: [], group: where.get(key)?.[0] ?? 'Otras',
  }));
  const order = e => [...GROUPS.map(g => g[0]), 'Otras', DERIVED].indexOf(e.group) * 1000 + (where.get(e.key)?.[1] ?? 999);
  base.sort((a, b) => order(a) - order(b));
  const seen = new Set(base.map(e => sign(e.stat, [], [])));
  const shorts = new Set(base.map(e => e.short));
  const derived = [];
  for (const d of boot.derived ?? []) {
    const stat = index.get(d.base);
    if (stat == null || index.has(d.id)) continue;
    const s = sign(stat, d.positions, d.vs);
    if (seen.has(s)) continue;
    seen.add(s);
    // Si dos se llaman igual, la derivada lleva también su nombre largo.
    const short = shorts.has(d.short) || !d.short ? `${d.short || d.name} (${d.name})` : d.short;
    shorts.add(short);
    derived.push({ key: d.id, name: d.name, short, stat, positions: d.positions, vs: d.vs, group: DERIVED });
  }
  built = [...base, ...derived];
  from = boot;
  return built;
}

/** Lo que pide una jugada, para saber si dos son la misma. */
const sign = (stat, positions, vs) =>
  `${stat}|${[...new Set(positions)].sort((a, b) => a - b)}|${[...new Set(vs)].sort((a, b) => a - b)}`;

/** Una jugada por su clave (o por su número, en filtros guardados por versiones anteriores). */
export function play(key) {
  const all = plays();
  return typeof key === 'number' ? all.find(e => e.stat === key && !e.positions.length && !e.vs.length)
    : all.find(e => e.key === key);
}

/** Las jugadas como las espera el motor: `did` (números) y `did_at` (en posiciones). */
export function conditions(keys) {
  const did = [];
  const did_at = [];
  for (const k of keys ?? []) {
    const e = play(k);
    if (!e) continue;
    if (!e.positions.length && !e.vs.length) did.push(e.stat);
    else did_at.push({ stat: e.stat, positions: e.positions, vs: e.vs });
  }
  return { did, did_at };
}

/** El catálogo ha cambiado (se han guardado los HUD). */
export function setDerived(list) {
  state.boot = { ...state.boot, derived: list };
}
