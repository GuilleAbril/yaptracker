// Tabla de rivales.

import { h } from './dom.js';
import { num, pctCell, sign, signed, won } from './format.js';
import { call, go, noteOf, query, state } from './store.js';
import { VList, header } from './vlist.js';

const STATS = [
  ['vpip', 'VPIP'], ['pfr', 'PFR'], ['3bet', '3-bet'], ['fold_3bet', 'F 3-bet'], ['steal', 'Robo'],
  ['bb_fold_steal', 'BB F robo'], ['cbet_f', 'C-bet'], ['fold_cbet_f', 'F c-bet'],
  ['wtsd', 'WTSD'], ['wsd', 'W$SD'], ['wwsf', 'WWSF'],
];
let sort = 'hands';
let desc = true;
let found = null;
let asked = 0;

const page = (from, count) => call('players', {
  filter: query(), sort, desc, from, count,
  search: search.value, minHands: Number(min.value),
});
const refresh = () => players.refresh();
const search = h('input', {
  type: 'search', placeholder: 'Buscar por nick', 'aria-label': 'Buscar por nick', spellcheck: false, oninput: refresh,
});
const min = h('select', { 'aria-label': 'Mínimo de manos', onchange: refresh },
  [1, 50, 100, 500, 1000, 5000].map(n => h('option', { value: n }, n === 1 ? 'Cualquier número de manos' : `Desde ${num(n)} manos`)));
const info = h('b');
const head = h('div');
const index = key => state.boot.stats.findIndex(s => s[0] === key);

const list = new VList({
  height: 34,
  fetch: async (from, count) => (await page(from, count)).rows,
  row: p => [
    h('span', { title: p.name }, p.name),
    h('span.faint', null, state.boot.sites.find(s => s[0] === p.site)?.[1]),
    h('span', null, num(p.hands)),
    h('span', { class: sign(p.net) }, won(p.net, p.bb)),
    h('span', { class: sign(p.bb100) }, signed(p.bb100, 1)),
    ...STATS.map(([k]) => pctCell(p, index(k))),
    h('span', null, p.af == null ? '–' : num(p.af, 2)),
    h('span.note-cell', { title: noteOf(p.site, p.name) }, noteOf(p.site, p.name)),
  ],
  open: p => go('summary', { player: { id: p.id, name: p.name, site: p.site } }),
});

const el = h('div.players', null, h('div.card.listing', null, h('div.info', null, info, search, min), head, list.el));

function renderHead() {
  info.textContent = `${num(found.count)} ${found.count === 1 ? 'rival' : 'rivales'}`;
  head.replaceChildren(header([
    ['name', 'Nick'], [null, 'Sala'], ['hands', 'Manos'], [state.unit === 'bb' ? 'bb' : 'net', 'Ganancia'], ['bb100', 'bb/100'],
    ...STATS.map(([k, label]) => [String(index(k)), label, state.boot.stats[index(k)][1]]),
    ['af', 'AF', 'Agresión postflop'],
    [null, 'Nota', 'Tu nota sobre el jugador: se escribe en «Resumen» con él elegido'],
  ], sort, desc, (key, down) => {
    sort = key;
    desc = down;
    refresh();
  }));
}

export const players = {
  el,
  async refresh() {
    const id = ++asked;
    const d = await page(0, 0);
    if (id !== asked) return;
    found = d;
    renderHead();
    list.reset(d.count);
  },
  look() {
    if (!found) return;
    // «Ganancia» ordena por lo mismo que enseña: euros o ciegas grandes.
    const gain = state.unit === 'bb' ? 'bb' : 'net';
    if ((sort === 'net' || sort === 'bb') && sort !== gain) {
      sort = gain;
      return refresh();
    }
    renderHead();
    list.reset(found.count, true);
  },
  /** Flechas para moverse por la lista; Intro abre el rival marcado. */
  key: e => list.key(e),
  time: () => found?.ms,
};
