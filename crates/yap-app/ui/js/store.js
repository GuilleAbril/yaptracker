// Estado compartido: filtro, pantalla y preferencias. Se recuerda entre sesiones.

import { conditions, play } from './catalog.js';

const { invoke } = window.__TAURI__.core;
export const call = (name, args) => invoke(name, args);
/** Avisos para esta ventana (`emit_to` con su etiqueta) o para todas (`emit`). El
 * `listen` general de Tauri 2 oiría también los dirigidos a otras ventanas. */
const here = window.__TAURI__.webviewWindow.getCurrentWebviewWindow();
export const on = (event, fn) => here.listen(event, e => fn(e.payload));

export const emptyFilter = () => ({
  player: null, // null: tú; si no, { id, name, site }
  preset: 'all',
  from: 0,
  to: 0xffffffff,
  game: 'cash',
  site: null,
  limits: [],
  positions: [],
  sizes: [],
  did: [], // claves de jugadas (`catalog.js`)
  // Lo que tiene que cumplir algún rival de la mesa.
  villain: emptyVillain(),
});

export const emptyVillain = () => ({ player: null, positions: [], did: [] });

/** Hay algo pedido del rival. */
export const hasVillain = (v = state.filter.villain) =>
  !!(v && (v.player || v.positions.length || v.did.length));

const saved = JSON.parse(localStorage.getItem('yap') ?? '{}');

export const state = {
  view: saved.view ?? 'summary',
  filter: { ...emptyFilter(), ...saved.filter },
  unit: saved.unit ?? 'money',
  theme: saved.theme ?? null,
  hidden: saved.hidden ?? [], // líneas apagadas de la gráfica
  group: saved.group ?? 'months',
  hud: saved.hud ?? 'table', // HUD del reproductor: 'table' (como en la mesa), 'all' u 'off'
  // HUD movidos con el ratón: «jugadores:sitio» -> [x, y] en % de la mesa. El sitio cuenta
  // desde el usuario, como en las salas, donde cada sitio de la mesa tiene su HUD.
  // Dónde se abre el reproductor: 'window' (una ventana aparte) o 'side' (junto a la lista).
  replayer: saved.replayer ?? 'window',
  // Cartas de los rivales en el reproductor: 'end' (solo al final, como en la mesa) o 'always'.
  reveal: saved.reveal ?? 'end',
  boot: null,
};

/** Lo que se recuerda entre sesiones (y comparten las ventanas). */
const KEYS = ['view', 'filter', 'unit', 'theme', 'hidden', 'group', 'hud', 'replayer', 'reveal'];
/** Lo que una ventana aparte toma de las demás cuando cambia. */
export const SHARED = ['unit', 'theme', 'hud', 'reveal'];

/** Guarda solo lo cambiado, sobre lo que haya: otra ventana puede haber guardado lo suyo. */
function save(patch) {
  const now = JSON.parse(localStorage.getItem('yap') ?? '{}');
  for (const k of Object.keys(patch)) if (KEYS.includes(k)) now[k] = state[k];
  localStorage.setItem('yap', JSON.stringify(now));
}

/** Guarda una preferencia sin avisar a nadie: quien la cambia ya se encarga. */
export function remember(patch) {
  Object.assign(state, patch);
  save(patch);
}

/** Lo que otra ventana ha cambiado de `SHARED`. Devuelve si cambió algo. */
export function adopt(text) {
  const saved = JSON.parse(text ?? '{}');
  let changed = false;
  for (const k of SHARED) {
    const v = saved[k] ?? (k === 'theme' ? null : state[k]);
    if (JSON.stringify(v) !== JSON.stringify(state[k])) {
      state[k] = v;
      changed = true;
    }
  }
  return changed;
}

const listeners = new Set();
export const onChange = fn => listeners.add(fn);

/** Notas de los jugadores (`notes.json`), por `sala:nick`. Las carga el arranque. */
const notes = new Map();
export async function loadNotes() {
  notes.clear();
  for (const n of await call('notes')) notes.set(`${n.site}:${n.name}`, n.text);
}
/** Una nota ha cambiado, en esta ventana o en otra: se apunta y se llama a `fn(nota)`. */
export const onNote = fn => on('note', n => {
  keepNote(n.site, n.name, n.text);
  fn(n);
});
export const noteOf = (site, name) => notes.get(`${site}:${name}`) ?? '';
/** Guarda la nota de un jugador (vacía: la quita). Las mesas la enseñan enseguida. */
export async function saveNote(site, name, text) {
  await call('note_set', { site, name, text });
  keepNote(site, name, text.trim());
}
function keepNote(site, name, text) {
  if (text) notes.set(`${site}:${name}`, text);
  else notes.delete(`${site}:${name}`);
}

/** Cambia algo del estado y avisa. `what` es 'filter', 'view', 'look' o 'data'. */
export function set(patch, what) {
  Object.assign(state, patch);
  save(patch);
  listeners.forEach(fn => fn(what));
}

export const setFilter = patch => set({ filter: { ...state.filter, ...patch } }, 'filter');

/** Cambia filtro y pantalla de una vez, para no pedir dos veces los datos. */
export function go(view, patch = {}) {
  set({ view, filter: { ...state.filter, ...patch } }, 'view');
  return true;
}

// Los ids de jugador cambian si se rehace la base de datos: se comprueba el nombre.
export async function checkPlayer() {
  const p = state.filter.player;
  if (!p) return;
  const ok = state.boot.heroes.some(x => x.id === p.id && x.name === p.name)
    || (await call('players', { filter: {}, sort: 'hands', desc: true, search: p.name, minHands: 0, from: 0, count: 1000 }))
      .rows.some(x => x.id === p.id && x.name === p.name);
  if (!ok) state.filter = { ...state.filter, player: null };
  const v = state.filter.villain;
  if (v.player && !(await call('players', { filter: {}, sort: 'hands', desc: true, search: v.player.name, minHands: 0, from: 0, count: 1000 }))
    .rows.some(x => x.id === v.player.id && x.name === v.player.name)) {
    state.filter = { ...state.filter, villain: { ...v, player: null } };
  }
}

/** Filtros guardados por versiones anteriores: jugadas por número y sin rival. Se quitan
 * las jugadas que ya no existen (una derivada borrada). */
export function upgradeFilter() {
  const keys = l => (l ?? []).map(k => play(k)?.key).filter(Boolean);
  const v = { ...emptyVillain(), ...state.filter.villain };
  state.filter = { ...state.filter, did: keys(state.filter.did), villain: { ...v, did: keys(v.did) } };
}

const DAY = 86400;
/** Comienzo del día de hoy, en la misma escala que las fechas de las manos. */
const today = () => {
  const d = new Date();
  return Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()) / 1000;
};
const monthStart = (back, years = false) => {
  const d = new Date();
  return (years ? Date.UTC(d.getFullYear() - back, 0) : Date.UTC(d.getFullYear(), d.getMonth() - back)) / 1000;
};
const END = 0xffffffff;

export const PRESETS = {
  all: ['Siempre', () => [0, END]],
  today: ['Hoy', () => [today(), END]],
  week: ['Últimos 7 días', () => [today() - 6 * DAY, END]],
  month30: ['Últimos 30 días', () => [today() - 29 * DAY, END]],
  month: ['Este mes', () => [monthStart(0), END]],
  lastMonth: ['Mes pasado', () => [monthStart(1), monthStart(0) - 1]],
  year: ['Este año', () => [monthStart(0, true), END]],
  lastYear: ['Año pasado', () => [monthStart(1, true), monthStart(0, true) - 1]],
};

export function range(f = state.filter) {
  return PRESETS[f.preset]?.[1]() ?? [f.from, f.to];
}

/** El filtro como lo espera el motor. */
export function query(f = state.filter) {
  const [from, to] = range(f);
  const v = f.villain;
  return {
    players: f.player ? [f.player.id] : null,
    from, to,
    game: f.game, site: f.site, limits: f.limits,
    positions: f.positions, sizes: f.sizes, ...conditions(f.did),
    villain: hasVillain(v) ? { player: v.player?.id ?? null, positions: v.positions, ...conditions(v.did) } : null,
  };
}

/** Las fechas del filtro, tal como está guardado: en una ventana aparte puede haber
 * cambiado desde que se abrió. */
export function savedRange() {
  const saved = JSON.parse(localStorage.getItem('yap') ?? '{}').filter;
  const [from, to] = range({ ...emptyFilter(), ...saved });
  return { from, to: Math.min(to, 0xffffffff) };
}
