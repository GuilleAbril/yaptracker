// Resumen de un jugador: cifras principales, gráfica, desgloses y estadísticas.

import { Chart } from './chart.js';
import { h, hideTip, showTip } from './dom.js';
import { MONTHS, holeName, limit, num, pct, pctCell, sign, signed, tourney, won } from './format.js';
import { call, go, noteOf, query, saveNote, set, setFilter, state } from './store.js';

const chart = new Chart();
const tiles = h('div.tiles');
const groups = h('div.card.groups');
const stats = h('div.stats');
const noteCard = h('div.card.note');
const el = h('div.summary', null, tiles, noteCard, h('div.top', null, h('div.card', null, chart.el), groups), stats);

let data = null;
let asked = 0;
let heat = 'bb100';
const S = {}; // número de cada estadística por su clave

export const summary = {
  el,
  async refresh() {
    state.boot.stats.forEach(([key], i) => { S[key] = i; });
    const id = ++asked;
    const d = await call('summary', { filter: query(), points: 1500 });
    if (id !== asked) return; // ya se ha pedido otra cosa
    data = d;
    this.look();
  },
  look() {
    if (!data) return;
    renderNote();
    renderTiles();
    chart.set(data.curve);
    renderGroups();
    renderStats();
  },
  time: () => data?.ms,
};

function renderTiles() {
  const t = data.total;
  const p = key => {
    const v = pct(t, S[key]);
    return v == null ? '–' : num(v, 1);
  };
  const tile = (label, value, note, cls = '') =>
    h('div.tile', null, h('small', null, label), h('b', { class: cls }, value), h('span', null, note));
  const cash = tourney() ? signed(t.net) + ' fichas' : signed(t.net / 100, 2) + ' €';
  const inBb = state.unit === 'bb';
  tiles.replaceChildren(
    tile('Ganancia', inBb ? signed(t.bb) + ' bb' : cash, inBb ? cash : signed(t.bb) + ' bb', sign(t.net)),
    evTile(t, tile),
    tile('bb/100', signed(t.bb100, 2), 'ciegas cada 100 manos', sign(t.bb100)),
    tile('Manos', num(t.hands), `en ${num(data.months.length)} ${data.months.length === 1 ? 'mes' : 'meses'}`),
    tile('VPIP / PFR / 3-bet', `${p('vpip')} / ${p('pfr')} / ${p('3bet')}`, 'entra / sube / resube'),
    tile('WTSD', p('wtsd'), 'va al showdown'),
    tile('W$SD', p('wsd'), 'gana en showdown'),
    tile('WWSF', p('wwsf'), 'gana tras ver flop'),
    tile('AF', t.af == null ? '–' : num(t.af, 2), 'agresión postflop'),
  );
}

// --- Nota sobre el rival elegido ---------------------------------------------------

/** De quién es la nota que se está escribiendo, y el temporizador para guardarla. */
let noteOwner = '';
/** La nota guardada cuando se enseñó (o se guardó) por última vez. */
let noteShown = '';
let noteTimer = 0;

function renderNote() {
  const p = state.filter.player;
  const rival = p && !state.boot.heroes.some(x => x.id === p.id);
  noteCard.hidden = !rival;
  if (!rival) return;
  const owner = `${p.site}:${p.name}`;
  const now = noteOf(p.site, p.name);
  const open = noteCard.querySelector('textarea');
  // No pisar lo que se escribe aquí; pero si la han cambiado desde una mesa, la nueva.
  if (owner === noteOwner && open && (now === noteShown || now === open.value.trim())) {
    noteShown = now;
    return;
  }
  noteShown = now;
  noteOwner = owner;
  clearTimeout(noteTimer);
  const status = h('small.note-status');
  const text = h('textarea', {
    rows: 1, spellcheck: true, value: noteOf(p.site, p.name),
    placeholder: `Tu nota sobre ${p.name}: cómo juega, lecturas… Se ve en el HUD (punto ámbar en su panel).`,
    'aria-label': `Nota sobre ${p.name}`,
  });
  const fit = () => {
    text.style.height = 'auto';
    text.style.height = `${text.scrollHeight + 2}px`;
  };
  const store = async () => {
    clearTimeout(noteTimer);
    if (text.value.trim() === noteOf(p.site, p.name)) return;
    const was = noteShown;
    noteShown = text.value.trim();
    try {
      await saveNote(p.site, p.name, text.value);
      status.textContent = text.value.trim() ? 'Guardada' : 'Nota quitada';
    } catch (e) {
      noteShown = was;
      status.textContent = `No se ha podido guardar: ${e}`;
    }
  };
  text.addEventListener('input', () => {
    fit();
    status.textContent = '';
    clearTimeout(noteTimer);
    noteTimer = setTimeout(store, 700);
  });
  text.addEventListener('blur', store);
  noteCard.replaceChildren(h('div.note-head', null, h('h3', null, 'Nota'), status), text);
  requestAnimationFrame(fit);
}

/** Ganancia con los all-in repartidos por equity, y cuánto se ha ganado por suerte. */
function evTile(t, tile) {
  const inBb = state.unit === 'bb';
  const show = (money, bb) => (inBb ? signed(bb) + ' bb' : tourney() ? signed(money) + ' fichas' : signed(money / 100, 2) + ' €');
  const luck = show(t.net - t.ev, t.bb - t.ev_bb);
  const el = tile('EV all-in', show(t.ev, t.ev_bb), `suerte en all-in: ${luck}`, sign(t.ev));
  el.title = 'Lo que habrías ganado si en cada all-in con cartas por salir el bote se hubiera repartido según la equity';
  return el;
}

const TABS = {
  months: ['Mes', k => `${MONTHS[(k % 100) - 1]} ${Math.floor(k / 100)}`, k => {
    const [y, m] = [Math.floor(k / 100), k % 100];
    return { preset: 'custom', from: Date.UTC(y, m - 1) / 1000, to: Date.UTC(y, m) / 1000 - 1 };
  }],
  limits: ['Límite', k => limit(k), k => ({ limits: [k] })],
  positions: ['Posición', k => state.boot.positions[k], k => ({ positions: [k] })],
  sizes: ['Mesa', k => `${k} jug.`, k => ({ sizes: [k] })],
  holes: ['Cartas'],
};

function renderGroups() {
  const group = TABS[state.group] ? state.group : 'months';
  const tabs = h('div.tabs', { role: 'tablist' }, Object.entries(TABS).map(([k, [label]]) =>
    h('button', {
      role: 'tab', 'aria-selected': String(k === group), class: k === group ? 'on' : '',
      onclick: () => set({ group: k }, 'look'),
    }, label)));
  groups.replaceChildren(tabs, group === 'holes' ? holes() : table(group));
}

function table(group) {
  const [, label, filter] = TABS[group];
  const rows = [...data[group]];
  if (group === 'months') rows.reverse();
  if (group === 'positions') {
    const order = [8, 9, 7, 6, 5, 4, 3, 2, 1, 0];
    rows.sort((a, b) => order.indexOf(a.key) - order.indexOf(b.key));
  }
  const value = r => (state.unit === 'bb' ? r.bb : r.net);
  const top = Math.max(...rows.map(r => Math.abs(value(r))), 1);
  const bar = r => h('i.bar', { class: sign(value(r)), style: { width: `${(Math.abs(value(r)) / top) * 100}%` } });
  return h('div.scroll', null, h('table', null,
    h('thead', null, h('tr', null, ['', 'Manos', 'Ganancia', 'bb/100', 'VPIP', 'PFR', '3-bet'].map(t => h('th', null, t)))),
    h('tbody', null, rows.map(r => h('tr', { title: 'Ver solo estas manos', onclick: () => setFilter(filter(r.key)) },
      h('td', null, label(r.key)),
      h('td', null, num(r.hands)),
      h('td.won', null, h('span', { class: sign(value(r)) }, won(r.net, r.bb)), bar(r)),
      h('td', { class: sign(r.bb100) }, signed(r.bb100, 2)),
      h('td', null, pctCell(r, S.vpip)), h('td', null, pctCell(r, S.pfr)), h('td', null, pctCell(r, S['3bet'])))))));
}

/** Rejilla de 13x13 con las manos iniciales. */
function holes() {
  const METRICS = { bb100: 'bb/100', vpip: 'VPIP', pfr: 'PFR', '3bet': '3-bet' };
  const by = new Map(data.holes.map(r => [r.key, r]));
  const value = r => (heat === 'bb100' ? r.bb100 : pct(r, S[heat]));
  const cells = Array.from({ length: 169 }, (_, k) => {
    const r = by.get(k);
    const v = r ? value(r) : null;
    // Ganar o perder va en dos tonos; los porcentajes, en uno de menos a más.
    const tone = heat !== 'bb100' ? '--line-showdown' : v > 0 ? '--up' : '--dn';
    const force = v == null ? 0 : heat === 'bb100' ? Math.min(1, Math.sqrt(Math.abs(v) / 400)) : v / 100;
    return h('div.cell', {
      style: { background: `color-mix(in srgb, var(${tone}) ${Math.round(force * 70)}%, var(--raised))` },
      onpointermove: e => r && showTip(e.clientX, e.clientY,
        h('strong', null, holeName(k)),
        h('div', null, 'Manos', h('b', null, num(r.hands))),
        h('div', null, 'Ganancia', h('b', null, won(r.net, r.bb))),
        h('div', null, 'bb/100', h('b', null, signed(r.bb100, 1))),
        ...['vpip', 'pfr', '3bet'].map(s => h('div', null, METRICS[s], h('b', null, pctCell(r, S[s]))))),
      onpointerleave: hideTip,
    }, h('b', null, holeName(k)), h('span', null, v == null ? '' : heat === 'bb100' ? signed(v) : num(v)));
  });
  const unseen = by.get(169)?.hands ?? 0;
  return h('div.holes', null,
    h('div.segment', null, Object.entries(METRICS).map(([k, label]) =>
      h('button', { class: heat === k ? 'on' : '', onclick: () => { heat = k; renderGroups(); } }, label))),
    h('div.grid', null, cells),
    unseen > 0 && h('small', null, state.filter.player && !state.boot.heroes.some(p => p.id === state.filter.player.id)
      ? `Solo las ${num(data.total.hands - unseen)} manos en que enseñó las cartas, que suelen ser las más fuertes.`
      : `Faltan ${num(unseen)} manos con cartas desconocidas.`));
}

const CARDS = [
  ['Antes del flop', ['vpip', 'pfr', 'rfi', 'limp', 'call_open', 'fold_open', '3bet', 'squeeze']],
  ['Ante resubidas', ['fold_3bet', 'call_3bet', '4bet', 'fold_4bet', '5bet']],
  ['Robos y ciegas', ['steal', 'bb_fold_steal', 'bb_3bet_steal', 'sb_fold_steal', 'sb_3bet_steal']],
];
const STREETS = [
  ['Ve la calle', 'saw_flop', 'saw_turn', 'saw_river'],
  ['C-bet', 'cbet_f', 'cbet_t', 'cbet_r'],
  ['Se retira ante c-bet', 'fold_cbet_f', 'fold_cbet_t', 'fold_cbet_r'],
  ['Sube la c-bet', 'raise_cbet_f', 'raise_cbet_t', 'raise_cbet_r'],
  ['Check-raise', 'xr_f', 'xr_t', 'xr_r'],
  ['Donk bet', 'donk_f'],
  ['Apuesta si no hay c-bet', 'bet_missed_cbet'],
];

/** Porcentaje que lleva a las manos en que se hizo. */
function link(key) {
  const i = S[key];
  const t = data.total;
  return h('button.stat', {
    title: `${state.boot.stats[i][1]}: ${num(t.acts[i])} de ${num(t.opps[i])} veces. Pulsa para ver esas manos.`,
    disabled: !t.acts[i],
    onclick: () => go('hands', { did: [key] }),
  }, pctCell(t, i));
}

function renderStats() {
  const t = data.total;
  stats.replaceChildren(
    ...CARDS.map(([title, keys]) => h('div.card', null, h('h3', null, title), h('table', null, h('tbody', null,
      keys.map(k => h('tr', null, h('td', null, state.boot.stats[S[k]][1]), h('td', null, link(k)),
        h('td.faint', { title: 'Veces que tuvo la ocasión' }, num(t.opps[S[k]])))))))),
    h('div.card', null, h('h3', null, 'Después del flop'), h('table', null,
      h('thead', null, h('tr', null, ['', 'Flop', 'Turn', 'River'].map(x => h('th', null, x)))),
      h('tbody', null, STREETS.map(([label, ...keys]) => h('tr', null, h('td', null, label),
        [0, 1, 2].map(i => h('td', null, keys[i] && link(keys[i])))))))),
  );
}
