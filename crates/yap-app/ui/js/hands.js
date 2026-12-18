// Lista de manos, con el reproductor al lado.

import { h, icon } from './dom.js';
import { card, fast, limit, num, sign, signed, tourney, when, won } from './format.js';
import { Replayer } from './replayer.js';
import { call, on, query, remember, set, state } from './store.js';
import { VList, header } from './vlist.js';

// Bits de `kind`, como en el motor.
const SNAP = 2;
const SHOWDOWN = 4;
const ALL_IN = 16;

let sort = 'time';
let desc = true;
let found = null;
let asked = 0;
/** Manos que han entrado en directo desde que se pidió la lista. */
let news = 0;

const list = new VList({
  height: 34,
  fetch: (from, count) => call('hands_page', { from, count }),
  row: r => [
    h('span', null, when(r.time)),
    h('span', null, limit(r.bb, r.sb), r.kind & SNAP ? h('small', null, ` ${fast(r.site)}`) : ''),
    h('span', null, state.boot.positions[r.position], h('small', null, ` /${r.players}`)),
    h('span.cards', null, r.hole[0] < 52 && r.hole.map(c => card(c))),
    h('span.cards', null, r.board.filter(c => c < 52).map(c => card(c))),
    h('span.faint', { title: 'Hubo showdown' }, r.kind & SHOWDOWN ? 'SD' : ''),
    // Columnas fijas: no cambian con el selector de € / bb. El EV solo se distingue
    // en las manos con all-in; en las demás es lo mismo y sale apagado.
    h('span', { class: sign(r.net) }, signed(r.net_bb, 1)),
    evCell(r, signed(r.ev_bb, 1)),
    h('span', { class: sign(r.net) }, money(r.net)),
    evCell(r, money(r.ev)),
  ],
  open: (r, i) => {
    if (state.replayer === 'side') {
      el.classList.add('split');
      replayer.open(r.hand);
      return;
    }
    // Cada mano en su ventana; si ya está abierta, la trae delante.
    call('open_window', { kind: 'replayer', init: { hand: r.hand, index: i } });
  },
});

// Un reproductor en su ventana ha ido a otra mano de la lista.
on('replayer-at', index => list.mark(index));

function money(v) {
  return tourney() ? signed(v) : signed(v / 100, 2) + ' €';
}

function evCell(r, text) {
  return r.kind & ALL_IN
    ? h('span', { class: sign(r.ev), title: 'Con el bote repartido según la equity del all-in' }, text)
    : h('span.faint', { title: 'Sin all-in: igual que la ganancia' }, text);
}

const replayer = new Replayer({
  step: by => list.select(list.selected + by),
  close: () => {
    el.classList.remove('split');
    list.selected = -1;
    list.schedule();
    list.el.focus();
  },
});

const head = h('div');
const info = h('div.info');
const el = h('div.hands', null, h('div.card.listing', null, info, head, list.el), replayer.el);

function renderHead() {
  const pick = (key, down) => {
    sort = key;
    desc = down;
    hands.refresh();
  };
  head.replaceChildren(header([
    ['time', 'Fecha'], ['limit', 'Límite'], [null, 'Pos.'], [null, 'Cartas'], [null, 'Mesa'], [null, ''],
    ['bb', 'bb', 'Ganancia en ciegas grandes'],
    ['ev_bb', 'EV bb', 'Ganancia en ciegas grandes con los all-in repartidos por equity'],
    ['net', tourney() ? 'Fichas' : 'Dinero', tourney() ? 'Ganancia en fichas' : 'Ganancia en euros'],
    ['ev', tourney() ? 'EV fichas' : 'EV €', 'Ganancia con los all-in repartidos por equity'],
  ], sort, desc, pick));
  // Con el reproductor abierto solo cabe una: la del selector de arriba.
  el.classList.toggle('in-bb', state.unit === 'bb');
  const side = state.replayer === 'side';
  info.replaceChildren(
    h('button.tool.where', {
      class: side ? '' : 'on',
      title: side
        ? 'Las manos se abren junto a la lista, de una en una. Clic para abrir cada una en su propia ventana'
        : 'Cada mano se abre en su propia ventana. Clic para abrirlas junto a la lista, de una en una',
      onclick: () => {
        remember({ replayer: side ? 'window' : 'side' });
        if (side) replayer.close();
        renderHead();
      },
    }, icon('window')),
    h('b', null, `${num(found.count)} manos`),
    h('span', { class: sign(found.net) }, won(found.net, found.bb)),
    h('span', { class: sign(found.ev), title: 'Con los all-in repartidos por equity' }, 'EV ', won(found.ev, found.ev_bb)),
    found.count ? '' : h('span', null, 'Prueba a quitar algún filtro.'),
    news > 0 ? h('button.news', { onclick: () => set({}, 'data') },
      `${num(news)} ${news === 1 ? 'mano nueva' : 'manos nuevas'} · Actualizar`) : '',
  );
}

export const hands = {
  el,
  async refresh() {
    const id = ++asked;
    const d = await call('select_hands', { filter: query(), sort, desc });
    if (id !== asked) return;
    found = d;
    news = 0;
    el.classList.remove('split');
    replayer.stop();
    list.reset(d.count);
    renderHead();
  },
  look() {
    if (!found) return;
    const at = list.selected;
    renderHead();
    list.reset(found.count, true);
    list.selected = at;
    replayer.draw();
  },
  /** Las flechas solo mueven la marca; la mano se abre con un clic o con Intro. Con el
   * reproductor al lado, Inicio, Fin y las flechas a los lados son suyos. */
  key(e) {
    const split = el.classList.contains('split');
    return list.key(e, !split) || (split && replayer.key(e));
  },
  time: () => found?.ms,
  noteChanged: n => replayer.noteChanged(n),
  /** Han entrado manos en directo: se avisa sin recargar la lista. */
  fresh(added) {
    news += added;
    if (found) renderHead();
  },
};
