// Calculadora de equity: manos o rangos de 2 a 6 jugadores, con mesa y cartas muertas.
// Va en su propia ventana (`float.js`); puede haber varias, y la de un reproductor le
// sigue paso a paso (`follow`).
//
// Como Flopzilla: el rango de cada jugador está siempre a la vista en su rejilla, y cada
// mano de la rejilla se pinta con su equity contra los demás (la media de sus combos);
// al pasar el ratón, el desglose combo a combo. La rejilla se pinta con un peso; el
// panel de herramientas (del jugador elegido) tiene el x % de las mejores manos, los
// palos, los combos sueltos y los rangos guardados. Las cartas de la mesa y las muertas
// se eligen en una baraja de 52 que no deja coger una carta ya usada. Se recalcula sola;
// el cálculo está en `yap_core::equity`.
//
// Con flop, bajo las rejillas está lo que liga el rango del jugador elegido con la mesa
// (`yap_core::hits`): cuántos combos de cada jugada y proyecto, y su equity. Al elegir
// algunas se ven en la rejilla y se puede quedar solo con ellas, o quitarlas, para el
// rango de la calle siguiente.

import { h, hideTip, icon, showTip } from './dom.js';
import { card, holeName, num } from './format.js';
import { call } from './store.js';

const MAX = 6;
const COLORS = ['--line-net', '--line-showdown', '--line-rest', '--line-ev', '--accent', '--axis'];
const SIGN = ['♣', '♦', '♥', '♠'];
const RANKS = '23456789TJQKA';
/** Palos en el orden de las salas: picas, corazones, diamantes, tréboles. */
const SUIT_ORDER = [3, 2, 1, 0];

// Las 1.326 manos, numeradas como en `yap_core::equity::combo_index`: con a > b,
// a·(a−1)/2 + b. Y la clase de la rejilla de cada una.
const COMBO = [];
for (let a = 1; a < 52; a++) for (let b = 0; b < a; b++) COMBO.push([a, b]);
const CLASS = COMBO.map(([a, b]) => {
  const [hi, lo] = [12 - (a >> 2), 12 - (b >> 2)];
  if (hi === lo) return hi * 13 + hi;
  return (a & 3) === (b & 3) ? hi * 13 + lo : lo * 13 + hi;
});
const BY_CLASS = Array.from({ length: 169 }, () => []);
CLASS.forEach((k, i) => BY_CLASS[k].push(i));
const isPair = k => Math.floor(k / 13) === k % 13;
const isSuited = k => Math.floor(k / 13) < k % 13;

/** ¿La mano `c` tiene los palos `s` (carta alta) y `t`? En las parejas da igual el orden. */
function suited(c, s, t) {
  const [a, b] = COMBO[c];
  if (isPair(CLASS[c])) return s !== t && (((a & 3) === s && (b & 3) === t) || ((a & 3) === t && (b & 3) === s));
  return (a & 3) === s && (b & 3) === t;
}

/** Cartas de un texto («Ah 7c 2d», «10h»), sin quejarse: solo para pintar. */
function cardsOf(text) {
  const out = [];
  for (const m of text.replace(/10/g, 'T').matchAll(/([2-9tjqka])([cdhs])/gi)) {
    out.push(RANKS.indexOf(m[1].toUpperCase()) * 4 + 'cdhs'.indexOf(m[2].toLowerCase()));
  }
  return out;
}
const cardText = c => RANKS[c >> 2] + 'cdhs'[c & 3];

/** Color de una equity (0 a 1): rojo, amarillo, verde. */
const hue = e => Math.round(Math.max(0, Math.min(1, e)) * 120);

const player = (text = '', more = {}) => ({ text, weights: new Uint8Array(COMBO.length), ...more });
/** Sin nada escrito se calcula con cualquier mano: así se ve en la rejilla. */
const ALL = new Uint8Array(COMBO.length).fill(100);
const visible = p => (p.text.trim() ? p.weights : ALL);

const calc = { players: [player(), player()], board: '', dead: '' };
/** Si sigue a un reproductor: la mano que se sigue ({ key, title }). */
let follow = null;
/** Lo que el usuario ha escrito a un jugador mientras se sigue la mano: «mano:sitio». */
const custom = new Map();
let result = null;
let error = null;
let asked = 0;
let timer = 0;
/** Jugador con el panel de herramientas, mano con sus combos a la vista en el panel y
 * peso con el que se pinta (0 a 100). */
let active = 0;
let focus = null;
let paintWeight = 100;
/** Adónde van las cartas de la baraja: 'board' o 'dead'. */
let deckFor = 'board';
let ranking = null;
/** Rangos guardados ({ name, text }). */
let saved = [];
/** Lo de cada jugador por mano y por clase, sacado de `result`. */
let byCombo = [];
let byClass = [];
/** El cartel de la mano bajo el ratón, para no rehacerlo a cada movimiento. */
const tip = { key: '', content: [] };
/** Sube cada vez que se pinta un resultado. */
let shown = 0;
/** Lo que liga cada mano con la mesa (`board_hits`): jugada + proyectos · 16, o −1 si
 * choca; `null` sin flop. Y las jugadas y proyectos elegidos: 'm3', 'd2'… */
let hits = null;
let hitsKey = '';
const picked = new Set();

// Piezas que se quedan: así, escribir no pierde el foco.
const el = h('div.equity');
const head = h('div.eq-head');
const rowsEl = h('div.eq-rows');
const mats = h('div.eq-mats');
const tools = h('div.eq-tools');
const deck = h('div.eq-cards52');
const status = h('p.eq-status');
const hitsEl = h('div.eq-hits.card');
const input = (placeholder, onInput) => h('input', {
  type: 'text', placeholder, spellcheck: false, autocomplete: 'off', oninput: e => onInput(e.target.value),
});
const boardIn = input('Ah 7c 2d', v => { calc.board = v; changed(); });
const deadIn = input('Cartas que no pueden salir', v => { calc.dead = v; changed(); });
const deckMode = h('div.segment');
const addBtn = h('button.primary.ghost', {
  onclick: () => { calc.players.push(player()); result = null; buildAll(); run(); },
}, '+ Añadir jugador');
const clearBtn = h('button.primary.ghost', {
  onclick: () => {
    Object.assign(calc, { players: [player(), player()], board: '', dead: '' });
    [result, error, focus, active] = [null, null, null, 0];
    buildAll();
    run();
  },
}, 'Vaciar');
let rows = [];
let grids = [];

/** Jugadores con el rango escrito cambiado, por leer. */
const dirty = new Set();

/** Algo ha cambiado: se calcula un poco después de la última tecla. */
function changed(i = null) {
  if (i != null) dirty.add(calc.players[i]);
  clearTimeout(timer);
  timer = setTimeout(async () => {
    const list = [...dirty];
    dirty.clear();
    await Promise.all(list.map(p => calc.players.indexOf(p)).filter(j => j >= 0).map(parse));
    paintAll();
    run();
  }, 150);
}

/** Lee el rango escrito de un jugador para la rejilla. */
async function parse(i) {
  const p = calc.players[i];
  try {
    p.weights = Uint8Array.from(await call('range_weights', { text: p.text }));
  } catch {
    // El error se ve al calcular.
  }
}

/** Pide lo que liga cada mano si la mesa o las muertas han cambiado. */
async function loadHits() {
  const key = `${calc.board}|${calc.dead}`;
  if (key === hitsKey) return;
  hitsKey = key;
  const n = cardsOf(calc.board).length;
  let next = null;
  if (n >= 3) {
    try {
      const r = await call('board_hits', { board: calc.board, dead: calc.dead });
      next = { ...r, hits: Int16Array.from(r.hits) };
    } catch {
      // El error de las cartas ya se ve al calcular.
    }
  }
  if (key !== hitsKey) return;
  if (hits?.made.length !== next?.made.length) picked.clear();
  hits = next;
  paintAll();
}

async function run() {
  loadHits();
  loadNext();
  const id = ++asked;
  if (calc.players.length < 2) {
    [result, error] = [null, null];
    return update();
  }
  const onBoard = cardsOf(calc.board).length;
  if (onBoard === 1 || onBoard === 2) {
    [result, error] = [null, `Falta${onBoard === 2 ? '' : 'n'} ${3 - onBoard} carta${onBoard === 2 ? '' : 's'} para el flop`];
    return update();
  }
  try {
    const r = await call('equity', { players: calc.players.map(p => p.text), board: calc.board, dead: calc.dead });
    if (id !== asked) return;
    [result, error] = [r, null];
  } catch (e) {
    if (id !== asked) return;
    [result, error] = [null, String(e)];
  }
  update();
}

/** Lo de cada mano y la media de cada clase, de lo que ha dado el cálculo. */
function digest() {
  byCombo = [];
  byClass = [];
  if (!result) return;
  for (const p of result.players) {
    const combos = new Map();
    const sum = new Float64Array(169);
    const mass = new Float64Array(169);
    for (const d of p.detail) {
      const [c, , e, , , m] = d;
      combos.set(c, d);
      sum[CLASS[c]] += e * m;
      mass[CLASS[c]] += m;
    }
    byCombo.push(combos);
    byClass.push(Array.from(sum, (s, k) => (mass[k] > 0 ? s / mass[k] : null)));
  }
}

/** Escribe como rango lo que hay en la rejilla del jugador y calcula. */
async function fromGrid(i) {
  const p = calc.players[i];
  p.text = await call('range_text', { weights: Array.from(p.weights) });
  rows[i].input.value = p.text;
  if (follow) custom.set(`${follow.key}:${p.seat}`, p.text);
  paintAll();
  run();
}

/** Pone un rango escrito a un jugador (de los guardados, por ejemplo). */
async function setText(i, text) {
  const p = calc.players[i];
  p.text = text;
  rows[i].input.value = text;
  if (follow) custom.set(`${follow.key}:${p.seat}`, text);
  await parse(i);
  paintAll();
  run();
}

/** «1 combo», «22,5 combos». */
const combos = n => `${num(n, n % 1 ? 1 : 0)} ${n === 1 ? 'combo' : 'combos'}`;

const nameOf = i => calc.players[i].name ?? `Jugador ${i + 1}`;

function setActive(i) {
  if (active === i) return;
  active = i;
  focus = null;
  rows.forEach((r, j) => r.el.classList.toggle('active', j === active));
  grids.forEach((g, j) => g.el.classList.toggle('active', j === active));
  buildTools();
  paintAll();
}

function buildRows() {
  rows = calc.players.map((p, i) => {
    const r = {
      input: h('input', {
        type: 'text', value: p.text, placeholder: 'Cualquier mano', spellcheck: false, autocomplete: 'off',
        onfocus: () => setActive(i),
        oninput: e => {
          p.text = e.target.value;
          if (follow) custom.set(`${follow.key}:${p.seat}`, p.text);
          changed(i);
        },
      }),
      combos: h('span.eq-combos'),
      bar: h('div'),
      pct: h('b.eq-pct'),
    };
    // Un clic en cualquier parte de la fila elige al jugador.
    r.el = h('div.eq-row', { class: i === active ? 'active' : '', style: { '--c': `var(${COLORS[i]})` }, onpointerdown: () => setActive(i) },
      h('button.eq-who', { title: `${p.name ?? ''}${p.name ? ': ' : ''}sus herramientas a la derecha`, onclick: () => setActive(i) },
        h('i'), h('span', null, nameOf(i))),
      r.input, r.combos, h('div.eq-bar', null, r.bar), r.pct,
      follow ? h('span') : h('button.x', {
        title: 'Quitar jugador', disabled: calc.players.length <= 2,
        onclick: () => {
          calc.players.splice(i, 1);
          active = Math.min(active, calc.players.length - 1);
          focus = null;
          result = null;
          buildAll();
          run();
        },
      }, icon('close')));
    return r;
  });
  rowsEl.replaceChildren(...rows.map(r => r.el));
  addBtn.disabled = calc.players.length >= MAX;
}

function update() {
  shown++;
  digest();
  rows.forEach((r, i) => {
    const p = result?.players[i];
    const e = p ? p.equity * 100 : null;
    const any = !calc.players[i].text.trim();
    r.combos.textContent = p ? `${num(p.combos, p.combos % 1 ? 1 : 0)} ${p.combos === 1 ? 'mano' : 'manos'}` : '';
    r.combos.title = any ? 'Sin nada escrito: cualquier mano' : '';
    r.bar.style.width = `${e ?? 0}%`;
    r.pct.textContent = e == null ? '' : `${num(e, 2)} %`;
  });
  grids.forEach((g, i) => {
    const p = result?.players[i];
    g.pct.textContent = p ? `${num(p.equity * 100, 1)} %` : '';
  });
  status.classList.toggle('bad', !!error);
  status.textContent = error
    ?? (calc.players.length < 2
      ? `${calc.players[0]?.name ?? 'Un jugador'} se queda solo en la mano: se lleva el bote.`
      : result
        ? result.exact
          ? `Exacto · ${num(result.ms, result.ms < 10 ? 1 : 0)} ms`
          : `Aproximado: ±${num(result.margin * 100, 2)} % · ${num(result.samples / 1e6, 1)} millones de repartos al azar en ${num(result.ms)} ms`
        : ' ');
  paintAll();
}

// --- Rejillas -----------------------------------------------------------------------

/** Cartas que no puede tener nadie: la mesa y las muertas. */
function blocked() {
  let m = 0n;
  for (const c of [...cardsOf(calc.board), ...cardsOf(calc.dead)]) m |= 1n << BigInt(c);
  return m;
}
const hit = (m, [a, b]) => ((m >> BigInt(a)) & 1n) || ((m >> BigInt(b)) & 1n);

function buildGrids() {
  grids = calc.players.map((p, i) => {
    let paint = null; // peso con el que se pinta al arrastrar; 0 para borrar
    const mark = k => {
      for (const c of BY_CLASS[k]) p.weights[c] = paint;
      paintCell(i, k);
    };
    const cells = Array.from({ length: 169 }, (_, k) => h('button.cell', {
      onpointerdown: e => {
        if (e.button !== 0) return;
        e.preventDefault();
        hideTip();
        setActive(i);
        // Si ya estaba entera con este peso, se borra; si no, se pinta.
        paint = BY_CLASS[k].every(c => p.weights[c] === paintWeight) ? 0 : paintWeight;
        mark(k);
        addEventListener('pointerup', () => {
          paint = null;
          fromGrid(i);
        }, { once: true });
      },
      onpointerenter: e => {
        if (e.buttons === 1 && paint != null) mark(k);
      },
      onpointermove: e => {
        if (e.buttons) return;
        // El contenido se hace una vez por mano (y cálculo); al moverse, solo se coloca.
        const key = `${i}:${k}:${shown}:${p.text}`;
        if (key !== tip.key) Object.assign(tip, { key, content: breakdown(i, k) });
        showTip(e.clientX, e.clientY, ...tip.content);
      },
      onpointerleave: hideTip,
      oncontextmenu: e => {
        e.preventDefault();
        setActive(i);
        focus = focus === k ? null : k;
        paintAll();
      },
    }, h('b', null, holeName(k)), h('small')));
    const g = {
      cells,
      pct: h('b.eq-mat-pct'),
      count: h('span.eq-mat-count'),
    };
    // Un clic en cualquier parte del recuadro elige al jugador, no solo en una mano.
    g.el = h('div.eq-mat', {
      class: i === active ? 'active' : '', style: { '--c': `var(${COLORS[i]})` },
      onpointerdown: e => { if (e.button === 0) setActive(i); },
    },
      h('div.eq-mat-head', null, h('i'), h('span.eq-mat-name', null, nameOf(i)), g.count, g.pct),
      h('div.grid', { oncontextmenu: e => e.preventDefault() }, cells));
    return g;
  });
  mats.style.setProperty('--n', Math.min(calc.players.length, 3));
  mats.replaceChildren(...grids.map(g => g.el),
    h('div.eq-legend', null, h('span', null, 'Equity de cada mano contra el resto'), h('i'), h('span', null, '0 %'),
      h('span', null, '50 %'), h('span', null, '100 %')));
}

function paintCell(i, k, m = blocked()) {
  const w = visible(calc.players[i]);
  const list = BY_CLASS[k];
  const live = list.filter(c => !hit(m, COMBO[c]));
  const sum = live.reduce((s, c) => s + w[c], 0);
  const frac = live.length ? sum / (100 * live.length) : 0;
  const cell = grids[i].cells[k];
  const e = byClass[i]?.[k];
  cell.style.setProperty('--fill', `${Math.round(frac * 100)}%`);
  cell.classList.toggle('in', frac > 0);
  cell.classList.toggle('heat', frac > 0 && e != null);
  cell.classList.toggle('low', frac < 0.5);
  if (e != null) cell.style.setProperty('--h', hue(e));
  cell.classList.toggle('dead', !live.length);
  cell.classList.toggle('focus', i === active && k === focus);
  // Con jugadas elegidas, en la rejilla del jugador se ven las manos que las tienen.
  const marking = i === active && picked.size > 0 && hits;
  const has = marking && live.some(c => w[c] && matches(c));
  cell.classList.toggle('pick', !!has);
  cell.classList.toggle('fade', !!marking && !has && frac > 0);
  cell.lastChild.textContent = frac > 0 && e != null ? num(e * 100, 0) : '';
}

function paintAll() {
  const m = blocked();
  grids.forEach((g, i) => {
    for (let k = 0; k < 169; k++) paintCell(i, k, m);
    let sum = 0;
    calc.players[i].weights.forEach((w, c) => { if (w && !hit(m, COMBO[c])) sum += w / 100; });
    const any = !calc.players[i].text.trim();
    g.count.textContent = any ? 'cualquier mano' : combos(sum);
  });
  paintTools();
  drawDeck();
  drawHits();
}

/** El cartel de una mano de la rejilla: su media y combo a combo. */
function breakdown(i, k) {
  const p = { weights: visible(calc.players[i]) };
  const m = blocked();
  const e = byClass[i]?.[k];
  const list = BY_CLASS[k];
  const inRange = list.filter(c => p.weights[c]);
  const kind = isPair(k) ? 'pareja' : isSuited(k) ? 'suited' : 'offsuit';
  const top = h('div.eq-tip-head', null, h('b', null, holeName(k)), h('span', null, `${kind} · ${nameOf(i)}`),
    e != null ? h('b.eq-tip-avg', { style: { '--h': hue(e) } }, `${num(e * 100, 1)} %`) : null);
  if (!inRange.length) return [top, h('p.faint', null, 'No está en el rango')];
  const split = inRange.some(c => (byCombo[i]?.get(c)?.[3] ?? -1) >= 0);
  const weighted = inRange.some(c => p.weights[c] < 100);
  const pct = x => `${num(x * 100, 1)} %`;
  const liga = c => (hits && hits.hits[c] >= 0 ? h('span.faint.eq-tip-hit', null, hits.made[hits.hits[c] & 15][0]) : h('span'));
  const cols = 1 + (split ? 2 : 0) + (weighted ? 1 : 0) + (hits ? 1 : 0);
  const table = h('div.eq-tip-list', { style: { 'grid-template-columns': `auto${' minmax(44px, auto)'.repeat(cols)}` } },
    h('span'), weighted ? h('span.faint', null, 'Peso') : null, h('span.faint', null, 'Equity'),
    split ? [h('span.faint', null, 'Gana'), h('span.faint', null, 'Empata')] : null,
    hits ? h('span') : null,
    inRange.map(c => {
      const d = byCombo[i]?.get(c);
      const cards = h('span.eq-tip-cards', null, card(COMBO[c][0]), card(COMBO[c][1]));
      if (hit(m, COMBO[c])) return [cards, h('span.faint.eq-tip-wide', { style: { '--span': (split ? 3 : 1) + (weighted ? 1 : 0) + (hits ? 1 : 0) } }, 'choca con la mesa')];
      if (!d) return [cards, h('span.faint.eq-tip-wide', { style: { '--span': (split ? 3 : 1) + (weighted ? 1 : 0) } }, error ? '' : '…'), hits ? liga(c) : null];
      return [cards, weighted ? h('span', null, `${p.weights[c]} %`) : null, h('b', { style: { '--h': hue(d[2]) } }, pct(d[2])),
        split ? [h('span', null, pct(d[3])), h('span', null, pct(d[4]))] : null, hits ? liga(c) : null];
    }));
  const out = inRange.length < list.length ? h('p.faint', null, `${list.length - inRange.length} de ${list.length} combos fuera del rango`) : null;
  return [top, table, out].filter(Boolean);
}

// --- Herramientas del jugador elegido -----------------------------------------------

let topSlider = null;
let topLabel = null;
let suitButtons = [];
let combosBox = null;
let summary = null;
let library = null;
let toolsFor = -1;

function buildTools() {
  const i = active;
  const p = calc.players[i];
  if (!p) return tools.replaceChildren();
  toolsFor = i;
  topLabel = h('b');
  topSlider = h('input', {
    type: 'range', min: 0, max: 100, step: 0.5, value: 0,
    oninput: async e => {
      ranking ??= await call('hand_ranking');
      const want = Number(e.target.value) / 100 * COMBO.length;
      p.weights.fill(0);
      let have = 0;
      for (const k of ranking) {
        if (have >= want) break;
        for (const c of BY_CLASS[k]) p.weights[c] = paintWeight;
        have += BY_CLASS[k].length;
      }
      paintAll();
    },
    onchange: () => fromGrid(i),
  });
  const weightLabel = h('b', null, `${paintWeight} %`);
  const weightSlider = h('input', {
    type: 'range', min: 5, max: 100, step: 5, value: paintWeight,
    oninput: e => { paintWeight = Number(e.target.value); weightLabel.textContent = `${paintWeight} %`; },
  });
  const setWeight = w => {
    paintWeight = w;
    weightSlider.value = w;
    weightLabel.textContent = `${w} %`;
  };

  // Palos para todo el rango: fila, palo de la carta alta; columna, el de la otra.
  suitButtons = [];
  const suits = h('div.eq-suits', null,
    h('span'), ...SUIT_ORDER.map(t => h('span', { class: `s${t}` }, SIGN[t])),
    ...SUIT_ORDER.flatMap(s => [h('span', { class: `s${s}` }, SIGN[s]), ...SUIT_ORDER.map(t => {
      const b = h('button', {
        title: s === t ? `Suited de ${SIGN[s]}` : `${SIGN[s]}${SIGN[t]}: offsuit y parejas`,
        onclick: () => toggleSuits(s, t),
      }, h('i', { class: `s${s}` }, SIGN[s]), h('i', { class: `s${t}` }, SIGN[t]));
      suitButtons.push([s, t, b]);
      return b;
    })]));

  combosBox = h('div.eq-hand');
  summary = h('p.eq-sum');
  library = h('div.eq-lib');
  tools.style.setProperty('--c', `var(${COLORS[i]})`);
  tools.replaceChildren(
    h('div.eq-tools-head', null, h('i'), h('b', null, `Rango de ${nameOf(i)}`)),
    summary,
    h('label.eq-slider', null, h('span', null, 'Mejores manos'), topSlider, topLabel),
    h('label.eq-slider', null,
      h('span', { title: 'Peso con el que se marcan las manos: 50 % es «la mitad de las veces»' }, 'Peso al marcar'),
      weightSlider, weightLabel),
    h('div.eq-weights', null, ...[100, 75, 50, 25].map(w => h('button', { onclick: () => setWeight(w) }, `${w} %`)),
      h('button', {
        title: 'Poner este peso a todas las manos del rango',
        onclick: () => { p.weights.forEach((w, c) => { if (w) p.weights[c] = paintWeight; }); fromGrid(i); },
      }, 'A todo')),
    h('div.eq-weights', null,
      h('button', { onclick: () => { p.weights.fill(0); fromGrid(i); } }, 'Ninguna'),
      h('button', { onclick: () => { p.weights.fill(paintWeight); fromGrid(i); } }, 'Todas')),
    h('div.eq-block', null, h('span.eq-label', null, 'Palos de todo el rango'), suits),
    h('div.eq-block', null, combosBox),
    library);
  drawLibrary();
  paintTools();
}

/** Quita un par de palos de todas las manos del rango o, si no estaba, lo pone. */
function toggleSuits(s, t) {
  const p = calc.players[active];
  const on = p.weights.some((w, c) => w && suited(c, s, t));
  for (const list of BY_CLASS) {
    const inRange = list.some(c => p.weights[c]);
    for (const c of list) {
      if (!suited(c, s, t)) continue;
      if (on) p.weights[c] = 0;
      else if (inRange) p.weights[c] = paintWeight;
    }
  }
  fromGrid(active);
}

function paintTools() {
  const p = calc.players[active];
  if (!p || !summary) return;
  if (toolsFor !== active) return buildTools();
  const m = blocked();
  let sum = 0;
  let total = 0;
  p.weights.forEach((w, c) => {
    if (hit(m, COMBO[c])) return;
    total += 1;
    sum += w / 100;
  });
  const share = p.weights.reduce((s, w) => s + w, 0) / COMBO.length;
  summary.textContent = `${combos(sum)} de ${num(total)} · ${num(share, 1)} % de las manos`;
  topLabel.textContent = `${num(share, 1)} %`;
  if (document.activeElement !== topSlider) topSlider.value = share;
  for (const [s, t, b] of suitButtons) b.classList.toggle('on', p.weights.some((w, c) => w && suited(c, s, t)));
  drawCombos();
}

/** Los combos de la mano elegida con el botón derecho: uno a uno. */
function drawCombos() {
  if (!combosBox) return;
  if (focus == null) {
    combosBox.replaceChildren(h('span.eq-label', null, 'Combos sueltos'),
      h('p.faint', null, 'Botón derecho sobre una mano de la rejilla para elegir sus combos uno a uno.'));
    return;
  }
  const p = calc.players[active];
  const m = blocked();
  const kind = isPair(focus) ? 'pareja' : isSuited(focus) ? 'suited' : 'offsuit';
  combosBox.replaceChildren(
    h('span.eq-label', null, `Combos de ${holeName(focus)} (${kind})`),
    h('div.eq-combo-list', null, BY_CLASS[focus].map(c => {
      const w = p.weights[c];
      const dead = hit(m, COMBO[c]);
      return h('button.eq-combo', {
        class: `${w ? 'on' : ''} ${dead ? 'dead' : ''}`,
        title: dead ? 'Choca con la mesa o las muertas' : w ? `Peso ${w} %: clic para quitarla` : 'Clic para ponerla',
        onclick: () => { p.weights[c] = w ? 0 : paintWeight; fromGrid(active); },
      }, card(COMBO[c][0]), card(COMBO[c][1]), w && w < 100 ? h('small', null, `${w}`) : '');
    })));
}

// --- Lo que liga con la mesa ----------------------------------------------------------

/** ¿La mano `c` tiene alguna de las jugadas o proyectos elegidos? Con `table`, con lo
 * que liga en otra mesa (la de la carta siguiente). */
function matches(c, table = hits?.hits) {
  const x = table?.[c] ?? -1;
  if (x < 0) return false;
  if (picked.has(`m${x & 15}`)) return true;
  for (let d = 0; d < hits.draws.length; d++) if ((x >> (4 + d)) & 1 && picked.has(`d${d}`)) return true;
  return false;
}

function drawHits() {
  const p = calc.players[active];
  if (!hits || !p) {
    hitsEl.hidden = true;
    return;
  }
  hitsEl.hidden = false;
  hitsEl.style.setProperty('--c', `var(${COLORS[active]})`);
  const w = visible(p);
  const made = hits.made.map(() => ({ n: 0, e: 0, mass: 0 }));
  const draws = hits.draws.map(() => ({ n: 0, e: 0, mass: 0 }));
  let total = 0;
  let chosen = 0;
  const eq = byCombo[active];
  hits.hits.forEach((x, c) => {
    if (x < 0 || !w[c]) return;
    const n = w[c] / 100;
    total += n;
    if (picked.size && matches(c)) chosen += n;
    const d = eq?.get(c);
    const add = s => {
      s.n += n;
      if (d) { s.e += d[2] * d[5]; s.mass += d[5]; }
    };
    add(made[x & 15]);
    draws.forEach((s, j) => { if ((x >> (4 + j)) & 1) add(s); });
  });
  const line = (key, [name, about], s) => {
    const share = total ? s.n / total : 0;
    const e = s.mass ? s.e / s.mass : null;
    return h('button.eq-hit', {
      class: `${picked.has(key) ? 'on' : ''} ${s.n ? '' : 'zero'}`,
      title: `${about}\nClic: ver estas manos en la rejilla (se pueden elegir varias)`,
      onclick: () => {
        if (picked.has(key)) picked.delete(key); else picked.add(key);
        paintAll();
      },
    }, h('span.eq-hit-name', null, name), h('span.eq-hit-n', null, s.n ? num(s.n, s.n % 1 ? 1 : 0) : ''),
    h('span.eq-hit-pct', null, s.n ? `${num(share * 100, 1)} %` : ''), h('span.eq-hit-bar', null, h('i', { style: { width: `${share * 100}%` } })),
    h('b.eq-hit-eq', e != null ? { style: { '--h': hue(e) }, title: 'Equity media de estas manos' } : null, e != null ? `${num(e * 100, 0)} %` : ''));
  };
  const head = (title) => h('div.eq-hit-head', null, h('span.eq-label', null, title), h('span', null, 'Combos'), h('span', null, '%'), h('span'),
    h('span', { title: 'Equity media' }, 'Eq.'));
  const keep = only => {
    const src = p.text.trim() ? p.weights : ALL;
    p.weights = Uint8Array.from(src, (x, c) => (x && hits.hits[c] >= 0 && matches(c) === only ? x : 0));
    picked.clear();
    fromGrid(active);
  };
  hitsEl.replaceChildren(
    h('div.eq-hits-top', null, h('i'), h('b', null, `Qué liga ${nameOf(active)} con la mesa`),
      h('span.faint', null, `${combos(total)}`),
      h('span.eq-grow'),
      picked.size
        ? [h('span.eq-hits-sel', null, `Elegidas: ${combos(chosen)} (${num(total ? chosen / total * 100 : 0, 1)} %)`),
          h('button.he-link', { title: 'Dejar en el rango solo las manos elegidas (para la calle siguiente)', onclick: () => keep(true) }, 'Quedarse solo con estas'),
          h('button.he-link', { title: 'Quitar del rango las manos elegidas', onclick: () => keep(false) }, 'Quitarlas'),
          h('button.he-link', { onclick: () => { picked.clear(); paintAll(); } }, 'Ninguna')]
        : h('span.faint', null, 'Clic en una jugada para verla en la rejilla')),
    h('div.eq-hits-cols', null,
      h('div.eq-hit-col', null, head('Jugadas hechas'), hits.made.map((m, j) => line(`m${j}`, m, made[j]))),
      cardsOf(calc.board).length < 5
        ? h('div.eq-hit-col', null, head('Proyectos'), hits.draws.map((d, j) => line(`d${j}`, d, draws[j])))
        : h('div.eq-hit-col', null, h('span.eq-label', null, 'Proyectos'), h('p.faint', null, 'En el river ya no hay proyectos.'))),
    nextSection(total ? chosen / total : 0));
}

// --- La carta siguiente (como la pestaña de Flopzilla) -------------------------------

/** Lo que pasa con cada carta que puede salir (`next_cards`): equity de cada jugador y
 * lo que liga cada mano. `null` sin flop o en el river. */
let next = null;
let nextKey = '';
/** Qué se enseña de cada carta: «eq» (equity) o «hits» (las jugadas elegidas). */
let nextMode = 'eq';

async function loadNext() {
  const n = cardsOf(calc.board).length;
  const key = n === 3 || n === 4 ? `${calc.players.map(p => p.text).join('|')}#${calc.board}|${calc.dead}` : '';
  if (key === nextKey) return;
  nextKey = key;
  let got = null;
  if (key) {
    try {
      const r = await call('next_cards', { players: calc.players.map(p => p.text), board: calc.board, dead: calc.dead });
      got = r.map(x => ({ ...x, hits: Int16Array.from(x.hits) }));
    } catch {
      // El error de las cartas o los rangos ya se ve al calcular.
    }
  }
  if (key !== nextKey) return;
  next = got;
  drawHits();
}

/** La parte de reparto de cada mano del jugador elegido que cumple lo elegido arriba,
 * con la mesa más una carta. */
function shareWith(x, w) {
  let total = 0;
  let chosen = 0;
  x.hits.forEach((v, c) => {
    if (v < 0 || !w[c]) return;
    total += w[c];
    if (matches(c, x.hits)) chosen += w[c];
  });
  return total ? chosen / total : null;
}

function nextSection(chosenNow) {
  if (!next?.length) return null;
  const p = calc.players[active];
  const street = cardsOf(calc.board).length === 3 ? 'turn' : 'river';
  const canEq = next.some(x => x.equity);
  const canHits = picked.size > 0;
  const mode = nextMode === 'hits' && canHits ? 'hits' : canEq ? 'eq' : canHits ? 'hits' : null;
  const now = mode === 'eq' ? result?.players[active]?.equity : chosenNow;
  const w = visible(p);
  const value = x => (mode === 'eq' ? x.equity?.[active] ?? null : mode === 'hits' ? shareWith(x, w) : null);
  const byCard = new Map(next.map(x => [x.card, value(x)]));
  const vals = [...byCard.values()].filter(v => v != null);
  const better = now == null ? 0 : vals.filter(v => v > now + 0.005).length;
  const worse = now == null ? 0 : vals.filter(v => v < now - 0.005).length;
  const add = c => {
    calc.board = `${calc.board.trim()} ${cardText(c)}`.trim();
    boardIn.value = calc.board;
    changed();
  };
  // Picas, corazones, diamantes y tréboles; del as al dos.
  const grid = h('div.eq-next-grid', null, [3, 2, 1, 0].flatMap(suit => Array.from({ length: 13 }, (_, i) => {
    const c = (12 - i) * 4 + suit;
    if (!byCard.has(c)) return h('span.eq-next-cell.out', null, card(c, 'mini'));
    const v = byCard.get(c);
    const d = v != null && now != null ? v - now : 0;
    const tone = v == null ? '' : d > 0.005 ? 'up' : d < -0.005 ? 'dn' : '';
    const strength = Math.min(1, Math.abs(d) / 0.15);
    return h('button.eq-next-cell', {
      class: tone, style: { '--k': strength.toFixed(2) },
      title: v == null
        ? `${cardText(c)}: no puede salir con las manos que hay`
        : `${cardText(c)}: ${num(v * 100, 1)} %${now != null ? ` (${d >= 0 ? '+' : ''}${num(d * 100, 1)})` : ''}\nClic: ponerla en la mesa`,
      onclick: () => add(c),
    }, card(c, 'mini'), h('small', null, v == null ? '–' : num(v * 100, 0)));
  })));
  return h('div.eq-next', null,
    h('div.eq-next-top', null,
      h('span.eq-label', null, `Con cada carta del ${street}`),
      h('div.segment', null,
        h('button', { class: mode === 'eq' ? 'on' : '', disabled: !canEq, title: canEq ? 'Equity del jugador con cada carta' : 'Hace falta otro jugador', onclick: () => { nextMode = 'eq'; drawHits(); } }, 'Equity'),
        h('button', { class: mode === 'hits' ? 'on' : '', disabled: !canHits, title: canHits ? 'Parte del rango con las jugadas elegidas arriba' : 'Elige antes jugadas o proyectos arriba', onclick: () => { nextMode = 'hits'; drawHits(); } }, 'Elegidas')),
      mode && now != null
        ? h('span.faint', null, mode === 'eq'
          ? `${nameOf(active)} tiene ahora ${num(now * 100, 1)} % de equity: mejora con ${better} cartas y empeora con ${worse}`
          : `Ahora el ${num(now * 100, 1)} % de ${nameOf(active)} tiene lo elegido: sube con ${better} cartas y baja con ${worse}`)
        : h('span.faint', null, mode ? '' : 'Elige jugadas arriba o añade otro jugador')),
    mode && grid);
}

// --- Rangos guardados ---------------------------------------------------------------

let libNote = '';
let libBad = false;
let askDelete = null;

function drawLibrary() {
  if (!library) return;
  // Al rehacerla, la lista se queda donde estaba: si no, lo que se pregunta al borrar
  // puede quedar fuera de la vista.
  const scroll = library.querySelector('.eq-lib-list')?.scrollTop ?? 0;
  const i = active;
  const p = calc.players[i];
  const name = h('input', {
    type: 'text', placeholder: 'Nombre del rango', spellcheck: false, autocomplete: 'off',
    onkeydown: e => { if (e.key === 'Enter') store(); },
  });
  const store = async () => {
    try {
      saved = await call('ranges_save', { name: name.value, text: p.text });
      [libNote, libBad] = [`Guardado «${name.value.trim()}»`, false];
    } catch (e) {
      [libNote, libBad] = [String(e), true];
    }
    drawLibrary();
  };
  const note = (text, bad = false) => { [libNote, libBad] = [text, bad]; drawLibrary(); };
  library.replaceChildren(...[
    h('div.eq-lib-head', null, h('span.eq-label', null, 'Rangos guardados'),
      h('button.he-link', {
        title: 'Añadir rangos de un archivo (.txt con «Nombre: rango» por línea, o .json)',
        onclick: async () => {
          try {
            const r = await call('ranges_import');
            if (!r) return;
            saved = r.list;
            note(`${r.added} ${r.added === 1 ? 'rango importado' : 'rangos importados'}${r.errors.length ? ` · ${r.errors.length} sin entender: ${r.errors.slice(0, 3).join('; ')}` : ''}`, r.errors.length > 0);
          } catch (e) {
            note(String(e), true);
          }
        },
      }, 'Importar'),
      h('button.he-link', {
        title: 'Guardar todos los rangos en un archivo',
        disabled: !saved.length,
        onclick: async () => {
          try {
            const path = await call('ranges_export', { names: null });
            if (path) note(`Exportados a ${path}`);
          } catch (e) {
            note(String(e), true);
          }
        },
      }, 'Exportar')),
    h('div.eq-lib-save', null, name,
      h('button', { disabled: !p.text.trim(), title: p.text.trim() ? `Guardar «${p.text}»` : 'Escribe o marca un rango primero', onclick: store },
        icon('save'), 'Guardar')),
    saved.length
      ? h('div.eq-lib-list', null, saved.map(s => h('div.eq-lib-item', { class: s.text === p.text ? 'on' : '' },
        h('button.eq-lib-use', { title: `${s.text}\nClic: ponérselo a ${nameOf(i)}`, onclick: () => { askDelete = null; setText(i, s.text).then(drawLibrary); } },
          h('b', null, s.name), h('small', null, s.text)),
        askDelete === s.name
          ? h('span.eq-lib-ask', null, '¿Borrarlo?',
            h('button.eq-yes', {
              title: `Borrar «${s.name}» para siempre`,
              onclick: async () => {
                askDelete = null;
                try {
                  saved = await call('ranges_delete', { name: s.name });
                  [libNote, libBad] = [`Borrado «${s.name}»`, false];
                } catch (e) {
                  [libNote, libBad] = [String(e), true];
                }
                drawLibrary();
              },
            }, 'Sí'),
            h('button.eq-no', { onclick: () => { askDelete = null; drawLibrary(); } }, 'No'))
          : h('button.he-link.danger', {
            title: 'Borrar este rango guardado (pregunta antes)',
            onclick: () => { askDelete = s.name; drawLibrary(); },
          }, 'Borrar'))))
      : h('p.faint', null, 'Aún no hay ninguno. Escribe o marca un rango, ponle nombre y guárdalo.'),
    libNote ? h('p.eq-lib-note', { class: libBad ? 'bad' : '' }, libNote) : null].filter(Boolean));
  const list = library.querySelector('.eq-lib-list');
  if (list) list.scrollTop = scroll;
  library.querySelector('.eq-lib-ask')?.scrollIntoView({ block: 'nearest' });
}

// --- Baraja para la mesa y las muertas ----------------------------------------------

function drawDeck() {
  const board = cardsOf(calc.board);
  const dead = cardsOf(calc.dead);
  // Las cartas de los jugadores con una mano concreta tampoco pueden salir.
  const held = new Map();
  calc.players.forEach((p, i) => {
    let one = -1;
    let n = 0;
    p.weights.forEach((w, c) => { if (w) { n++; one = c; } });
    if (n === 1) for (const x of COMBO[one]) held.set(x, nameOf(i));
  });
  const set = (b, d) => {
    calc.board = boardIn.value = b.map(cardText).join(' ');
    calc.dead = deadIn.value = d.map(cardText).join(' ');
    changed();
  };
  const pick = c => {
    if (board.includes(c)) return set(board.filter(x => x !== c), dead);
    if (dead.includes(c)) return set(board, dead.filter(x => x !== c));
    if (deckFor === 'board' && board.length < 5) set([...board, c], dead);
    else if (deckFor === 'dead') set(board, [...dead, c]);
  };
  deckMode.replaceChildren(...[['board', 'Mesa'], ['dead', 'Muertas']].map(([k, label]) => h('button', {
    class: deckFor === k ? 'on' : '', onclick: () => { deckFor = k; drawDeck(); },
  }, label)));
  const full = deckFor === 'board' && board.length >= 5;
  deck.replaceChildren(...SUIT_ORDER.flatMap(s => Array.from({ length: 13 }, (_, r) => {
    const c = (12 - r) * 4 + s;
    const where = board.includes(c) ? 'in-board' : dead.includes(c) ? 'in-dead' : '';
    const who = held.get(c);
    return h('button', {
      class: where,
      disabled: !where && (who != null || full),
      title: where === 'in-board' ? 'En la mesa: clic para quitarla'
        : where === 'in-dead' ? 'Muerta: clic para quitarla'
          : who != null ? `La tiene ${who}` : full ? 'La mesa ya tiene 5 cartas' : deckFor === 'board' ? 'A la mesa' : 'Muerta',
      onclick: () => pick(c),
    }, card(c));
  })));
}

function buildHead() {
  head.replaceChildren(...[
    h('h3', null, follow ? 'Equity' : 'Calculadora de equity'),
    follow ? h('span.faint', null, follow.title) : null,
    follow ? h('span.eq-follow', null, h('i'), 'Sigue al reproductor') : null,
    h('span.eq-grow'),
    status,
    ...extraHead].filter(Boolean));
}

/** Botones que pone la ventana (fijar encima, otra calculadora). */
let extraHead = [];

function buildAll() {
  boardIn.value = calc.board;
  deadIn.value = calc.dead;
  if (active >= calc.players.length) active = 0;
  addBtn.hidden = clearBtn.hidden = !!follow;
  buildHead();
  buildRows();
  buildGrids();
  buildTools();
  update();
}

el.replaceChildren(
  head,
  h('div.eq-top.card', null,
    rowsEl,
    h('div.eq-foot', null, addBtn, clearBtn,
      h('p.faint.eq-help', null, 'Manos (AsKd), rangos (QQ+, AKs, A5s-A2s), el x % de las mejores (15%), con peso (AKo:0.5) o nada: cualquier mano.'))),
  h('div.eq-board.card', null,
    h('div.eq-board-side', null,
      h('label', null, h('span', null, 'Mesa'), boardIn),
      h('label', null, h('span', null, 'Muertas'), deadIn),
      h('div.eq-board-mode', null, h('span.faint', null, 'Las cartas van a'), deckMode)),
    deck),
  h('div.eq-body', null, h('div.eq-left', null, mats, hitsEl), h('div.eq-side.card', null, tools)));
buildAll();

export const equity = {
  el,
  /** Botones de la ventana para la cabecera. */
  headButtons(...buttons) {
    extraHead = buttons;
    buildHead();
  },
  async refresh() {
    saved = await call('ranges_list').catch(() => []);
    drawLibrary();
    if (!result && !error) {
      await Promise.all(calc.players.map((_, i) => parse(i)));
      paintAll();
      await run();
    }
  },
  /** Otra ventana ha cambiado los rangos guardados. */
  ranges(list) {
    saved = list;
    drawLibrary();
  },
  /** Pone la calculadora como está la mano del reproductor. Lo que el usuario haya
   * escrito a un jugador se queda mientras sea la misma mano. */
  async follow(now) {
    const sameHand = follow?.key === now.key;
    if (!sameHand) custom.clear();
    const activeSeat = sameHand ? calc.players[active]?.seat : null;
    follow = now;
    calc.players = now.players.map(p => {
      const text = custom.get(`${now.key}:${p.seat}`) ?? p.cards;
      const old = sameHand && calc.players.find(o => o.seat === p.seat);
      return old && old.text === text ? old : player(text, { name: p.name, seat: p.seat });
    });
    calc.board = now.board;
    calc.dead = now.dead;
    const at = calc.players.findIndex(p => p.seat === activeSeat);
    if (at < 0) focus = null;
    active = Math.max(0, at);
    toolsFor = -1;
    await Promise.all(calc.players.map((p, i) => (p.text && !p.weights.some(Boolean) ? parse(i) : null)));
    buildAll();
    run();
  },
};
