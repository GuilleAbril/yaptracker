import { h } from './dom.js';
import { state } from './store.js';

const number = digits => new Intl.NumberFormat('es-ES', {
  minimumFractionDigits: digits, maximumFractionDigits: digits, useGrouping: 'always',
});
const F = [number(0), number(1), number(2)];
const MINUS = '−';

export function num(v, digits = 0) {
  const text = F[digits].format(v);
  return /[1-9]/.test(text) ? text.replace('-', MINUS) : text.replace('-', ''); // nada de «−0»
}
export const signed = (v, digits = 0) => (Number(v.toFixed(digits)) > 0 ? '+' : '') + num(v, digits);
/** Cómo llama cada sala a sus mesas rápidas (en cada mano, mesa nueva). */
export const fast = site => ({ 3: 'Zoom', 4: 'Go Fast' })[site] ?? 'Snap';
export const tourney = () => state.filter.game === 'tourney';

/** Importe de una fila que trae `net` (céntimos o fichas) y `bb` (ciegas). */
export function won(net, bb, chips = tourney()) {
  if (state.unit === 'bb') return signed(bb, 1) + ' bb';
  return chips ? signed(net) : signed(net / 100, 2) + ' €';
}

export const sign = v => (v > 0 ? 'up' : v < 0 ? 'dn' : 'zero');

/** Porcentaje de una estadística de un total, o null si nunca tuvo ocasión. */
export const pct = (agg, stat) => (agg.opps[stat] ? (100 * agg.acts[stat]) / agg.opps[stat] : null);

/** Celda de porcentaje. Con pocas ocasiones sale apagada: no es de fiar. */
export function pctCell(agg, stat, digits = 1) {
  const v = pct(agg, stat);
  return h('span', { class: agg.opps[stat] < 20 ? 'faint' : '' }, v == null ? '–' : num(v, digits));
}

export function limit(bb, sb, chips = tourney()) {
  const one = v => (chips ? num(v) : num(v / 100, 2));
  return chips ? `${sb ? one(sb) + '/' : ''}${one(bb)}` : `NL${num(bb)}`;
}

// Las fechas son la hora local que escribió la sala, guardada como si fuera UTC.
export const date = t => new Date(t * 1000);
const two = n => String(n).padStart(2, '0');
export const MONTHS = ['ene', 'feb', 'mar', 'abr', 'may', 'jun', 'jul', 'ago', 'sep', 'oct', 'nov', 'dic'];

export function day(t) {
  const d = date(t);
  return `${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]} ${d.getUTCFullYear()}`;
}

export function when(t) {
  const d = date(t);
  return `${two(d.getUTCDate())}/${two(d.getUTCMonth() + 1)}/${two(d.getUTCFullYear() % 100)} ${two(d.getUTCHours())}:${two(d.getUTCMinutes())}`;
}

const RANKS = '23456789TJQKA';
const SUITS = ['♣', '♦', '♥', '♠'];
export const rank = i => RANKS[i];

export function card(c, size = '') {
  if (c > 51) return h('span.pc.back', { class: size });
  const r = RANKS[c >> 2];
  return h('span.pc', { class: `s${c & 3} ${size}` }, h('b', null, r === 'T' ? '10' : r), h('i', null, SUITS[c & 3]));
}

/** Nombre de una clase de mano inicial: fila y columna de la rejilla de 13x13. */
export function holeName(k) {
  const [row, col] = [Math.floor(k / 13), k % 13];
  const r = i => RANKS[12 - i];
  return row === col ? r(row) + r(row) : row < col ? r(row) + r(col) + 's' : r(col) + r(row) + 'o';
}
