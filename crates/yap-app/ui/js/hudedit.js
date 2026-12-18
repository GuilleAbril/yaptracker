// Pantalla «HUD»: crear y editar los HUD (rejillas de estadísticas con su nombre, su
// color y lo que se espera de un jugador normal) y las estadísticas derivadas (una de
// base solo en unas posiciones y contra quien abrió desde otras). Los cálculos están en
// `yap_core::hud`.
//
// Lo que se cambia se ve enseguida aquí, pero el reproductor y las mesas siguen con lo
// guardado hasta pulsar «Guardar» (o Ctrl+S). Cada cambio se puede deshacer (Ctrl+Z) y
// rehacer (Ctrl+Y): se guarda una copia de todo tras cada uno; al escribir, las
// pulsaciones seguidas en el mismo sitio cuentan como un solo cambio.
//
// Cada HUD dice también dónde van sus paneles al abrir una mesa o un reproductor
// (`Layout::places`): se colocan con el ratón en una mesa de ejemplo, como las pinta
// `yap_hud` (mismo óvalo, mismo lado del asiento).

import { h, icon } from './dom.js';
import { hudBox } from './replayer.js';
import { setDerived } from './catalog.js';
import { call, savedRange, set as setState, state } from './store.js';

/** Botones de posición: texto y posiciones del motor (`stats::position`). */
const POS = [['EP', [3, 4, 5, 6, 7]], ['MP', [2]], ['CO', [1]], ['BTN', [0]], ['SB', [8]], ['BB', [9]]];
/** Nadie abrió el bote (en «contra quien abre»). */
const NONE = 10;
const PALETTE = ['#ffffff', '#b4c7e7', '#f4a742', '#a9d18e', '#ff5050', '#5b9bd5', '#f4b183', '#ffe699', '#c39bd3'];
const SPECIAL = [['hands', 'Manos'], ['name', 'Nick'], ['af', 'AF (agresión postflop)'], ['bb100', 'bb/100']];

let setup = null; // { config, defaults, base }
let cfg = null; // lo que se edita
let sel = null; // id del HUD que se edita
let at = null; // [fila, columna] de la celda elegida
let draft = null; // estadística derivada que se edita (copia), o null
let previewTimer = 0;
/** Lo guardado, para saber si hay algo sin guardar. */
let savedJson = '';
/** Copias de todo tras cada cambio, y en cuál estamos. */
let history = [];
let now = 0;
/** Lo último que se cambió escribiendo y cuándo (para juntar las pulsaciones). */
let lastKey = '';
let lastTime = 0;
const HISTORY = 200;
let askDelete = false;
/** Lo último que ha dado la vista previa (para la mesa de ejemplo) y sus asientos. */
let lastDto = null;
let seats = 6;

const status = h('span.faint.he-status');
const saveBtn = h('button.primary.he-save', { title: 'Guardar los cambios (Ctrl+S): los usarán el reproductor y las mesas', onclick: () => save() }, 'Guardar');
const discardBtn = h('button', { title: 'Volver a lo guardado', onclick: () => discard() }, 'Descartar');
const undoBtn = h('button.he-undo', { title: 'Deshacer (Ctrl+Z)', onclick: () => undo() }, '↶');
const redoBtn = h('button.he-undo', { title: 'Rehacer (Ctrl+Y)', onclick: () => redo() }, '↷');
const saveBar = h('div.he-savebar', null, h('div.he-savebtns', null, saveBtn, discardBtn, undoBtn, redoBtn), status);
const listEl = h('div.card.he-list');
const editorEl = h('div.card.he-editor');
const statsEl = h('div.card.he-stats');
const placesEl = h('div.card.he-places');
const el = h('div.hudedit', null, listEl, h('div.he-main', null, editorEl, placesEl, statsEl));

const layout = () => cfg.layouts.find(l => l.id === sel) ?? cfg.layouts[0];
const newId = p => `${p}-${Date.now().toString(36)}${Math.floor(Math.random() * 1e4).toString(36)}`;

/** Nombre corto de lo que pide una celda. */
function statShort(key) {
  const special = SPECIAL.find(s => s[0] === key);
  if (special) return special[1].split(' ')[0];
  const d = cfg.stats.find(s => s.id === key);
  if (d) return d.short;
  return setup.base.find(b => b[0] === key)?.[2] ?? '?';
}

/** Nombre largo, para los desplegables y las ayudas. */
function statName(key) {
  const special = SPECIAL.find(s => s[0] === key);
  if (special) return special[1];
  const d = cfg.stats.find(s => s.id === key);
  if (d) return d.name;
  return setup.base.find(b => b[0] === key)?.[1] ?? 'Ya no existe';
}

/** Algo ha cambiado: se apunta para deshacerlo y se rehace lo que se ve. `key`: dónde
 * se está escribiendo (las pulsaciones seguidas en el mismo sitio son un solo cambio). */
function changed({ inspector = false, key = '' } = {}) {
  record(key);
  renderList();
  renderGrid();
  if (inspector) renderInspector();
  schedulePreview();
  paintSave();
}

/** Guarda una copia de cómo ha quedado todo, para poder volver a ella. */
function record(key = '') {
  const json = JSON.stringify(cfg);
  if (json === history[now]) return;
  const t = Date.now();
  if (key && key === lastKey && t - lastTime < 1500 && now > 0) {
    history[now] = json;
  } else {
    history.splice(now + 1);
    history.push(json);
    if (history.length > HISTORY) history.shift();
    now = history.length - 1;
  }
  lastKey = key;
  lastTime = t;
}

/** Vuelve a una copia: lo que se edita pasa a ser eso y se pinta todo otra vez. */
function restore(json) {
  cfg = JSON.parse(json);
  if (!cfg.layouts.some(l => l.id === sel)) sel = cfg.active;
  const l = layout();
  if (at && !l.rows[at[0]]?.[at[1]]) at = null;
  draft = null;
  askDelete = false;
  lastKey = '';
  renderAll();
  paintSave();
}

function undo() {
  if (now <= 0) return;
  now--;
  restore(history[now]);
}

function redo() {
  if (now >= history.length - 1) return;
  now++;
  restore(history[now]);
}

const dirty = () => JSON.stringify(cfg) !== savedJson;

/** Los botones de guardar y deshacer, según lo que haya. */
function paintSave() {
  const d = dirty();
  saveBtn.disabled = !d;
  discardBtn.disabled = !d;
  undoBtn.disabled = now <= 0;
  redoBtn.disabled = now >= history.length - 1;
  if (d) status.textContent = 'Cambios sin guardar: el reproductor y las mesas siguen con lo de antes';
  else if (status.textContent.startsWith('Cambios')) status.textContent = '';
}

async function save() {
  if (!dirty()) return;
  try {
    await call('hud_save', { config: cfg });
    savedJson = JSON.stringify(cfg);
    setDerived(cfg.stats); // para las jugadas de los filtros
    paintSave();
    status.textContent = 'Guardado: ya se usa en el reproductor y en las mesas';
  } catch (e) {
    status.textContent = String(e);
  }
}

function discard() {
  if (!dirty()) return;
  cfg = JSON.parse(savedJson);
  record();
  restore(savedJson);
}

// Cerrar la ventana con cambios sin guardar: se pregunta antes (la ventana se destruye
// al cerrarla y lo no guardado se perdería).
let closing = false;
const win = window.__TAURI__.window.getCurrentWindow();
win.onCloseRequested(e => {
  if (closing || !cfg || !dirty()) return;
  e.preventDefault();
  if (document.querySelector('.ask-close')) return;
  setState({ view: 'hud' }, 'view');
  const close = async keep => {
    if (keep) {
      await save();
      if (dirty()) return; // no se ha podido guardar: el error sale en la pantalla
    }
    closing = true;
    win.close();
  };
  const box = h('div.ask-close', { role: 'dialog', 'aria-modal': 'true' },
    h('div.card', null,
      h('h3', null, 'Hay cambios sin guardar en los HUD'),
      h('p', null, 'Si cierras sin guardar se pierden, y el reproductor y las mesas siguen con lo de antes.'),
      h('div.buttons', null,
        h('button.primary', { onclick: () => close(true) }, 'Guardar y cerrar'),
        h('button', { onclick: () => close(false) }, 'Cerrar sin guardar'),
        h('button', { onclick: () => box.remove() }, 'Cancelar'))));
  box.addEventListener('keydown', e => e.key === 'Escape' && box.remove());
  document.body.append(box);
  box.querySelector('button').focus();
});

// Ctrl+Z, Ctrl+Y (o Ctrl+Mayús+Z) y Ctrl+S mientras se ve esta pantalla.
addEventListener('keydown', e => {
  if (!cfg || !el.isConnected || el.offsetParent === null || !e.ctrlKey || e.altKey) return;
  const k = e.key.toLowerCase();
  if (k === 'z' && !e.shiftKey) undo();
  else if (k === 'y' || (k === 'z' && e.shiftKey)) redo();
  else if (k === 's') save();
  else return;
  e.preventDefault();
});

// --- Lista de HUD ------------------------------------------------------------------

function renderList() {
  const item = l => h('button.he-item', {
    class: `${l.id === sel ? 'on' : ''}`,
    onclick: () => { sel = l.id; at = null; askDelete = false; renderAll(); },
  }, h('span', null, l.name), l.id === cfg.active ? h('small.he-active', null, 'En uso') : null);
  const l = layout();
  listEl.replaceChildren(
    saveBar,
    h('h3', null, 'Tus HUD'),
    h('div.he-items', null, cfg.layouts.map(item)),
    h('div.he-actions', null,
      h('button.primary', {
        disabled: l.id === cfg.active,
        title: 'Este HUD es el que se verá en las mesas y en el reproductor',
        onclick: () => { cfg.active = l.id; changed(); },
      }, l.id === cfg.active ? 'En uso' : 'Usar este'),
      h('button', {
        onclick: () => {
          const n = { id: newId('hud'), name: 'Nuevo HUD', grid: true, rows: [[cellOf('vpip'), cellOf('pfr'), cellOf('3bet'), cellOf('hands')]] };
          cfg.layouts.push(n);
          sel = n.id;
          at = [0, 0];
          changed({ inspector: true });
          renderEditorHead();
        },
      }, '+ Nuevo'),
      h('button', {
        onclick: () => {
          const n = { ...structuredClone(l), id: newId('hud'), name: `${l.name} (copia)` };
          cfg.layouts.push(n);
          sel = n.id;
          changed();
          renderEditorHead();
        },
      }, 'Duplicar'),
      h('button', {
        disabled: cfg.layouts.length < 2,
        class: askDelete ? 'danger' : '',
        onclick: () => {
          if (!askDelete) { askDelete = true; renderList(); return; }
          askDelete = false;
          cfg.layouts = cfg.layouts.filter(x => x.id !== l.id);
          if (cfg.active === l.id) cfg.active = cfg.layouts[0].id;
          sel = cfg.layouts[0].id;
          at = null;
          changed();
          renderAll();
        },
      }, askDelete ? '¿Borrar de verdad?' : 'Borrar')),
    h('button.he-link', {
      title: 'Vuelve a añadir los HUD de serie que falten',
      onclick: () => {
        for (const d of setup.defaults.layouts) if (!cfg.layouts.some(x => x.id === d.id)) cfg.layouts.push(structuredClone(d));
        changed();
      },
    }, 'Recuperar los de serie'),
    h('p.faint.he-help', null, 'Los números salen del color de cada celda. Si se salen de lo esperado llevan una marca: azul si están por debajo, roja si están por encima. Apagados: aún hay pocas manos.'));
}

// --- Editor del HUD elegido ----------------------------------------------------------

const nameIn = h('input.he-name', {
  type: 'text', spellcheck: false,
  oninput: e => { layout().name = e.target.value; changed({ key: 'name' }); },
});
const gridIn = h('input', { type: 'checkbox', onchange: e => { layout().grid = e.target.checked; changed(); } });
/** Tamaño de los paneles, en % del normal (`Layout::size`, de 60 a 180). */
const sizeIn = h('input', {
  type: 'range', min: 60, max: 180, step: 5,
  oninput: e => setSize(Number(e.target.value), true),
});
const sizeOut = h('output.he-sizeval');
function setSize(pct, typing = false) {
  pct = Math.max(60, Math.min(180, Math.round(pct / 5) * 5));
  layout().size = pct / 100;
  sizeIn.value = pct;
  sizeOut.textContent = `${pct} %`;
  changed({ key: typing ? 'size' : '' });
}
const sizeEl = h('div.he-size', { title: 'Tamaño de los paneles en las mesas y en el reproductor' },
  h('span', null, 'Tamaño'),
  h('button', { onclick: () => setSize(Math.round((layout().size ?? 1) * 100) - 10) }, '−'),
  sizeIn,
  h('button', { onclick: () => setSize(Math.round((layout().size ?? 1) * 100) + 10) }, '+'),
  sizeOut,
  h('button.he-link', { title: 'Volver al tamaño normal (100 %)', onclick: () => setSize(100) }, 'Normal'));
const gridEl = h('div.he-grid');
const inspectorEl = h('div.he-inspector');
const previewEl = h('div.he-preview');
const previewWho = h('small.faint');

function renderEditorHead() {
  const l = layout();
  nameIn.value = l.name;
  gridIn.checked = l.grid;
  const pct = Math.round((l.size ?? 1) * 100);
  sizeIn.value = pct;
  sizeOut.textContent = `${pct} %`;
}

function cellOf(stat) {
  return { stat, label: statShort(stat), color: '#ffffff' };
}

function renderGrid() {
  const l = layout();
  const chip = (c, r, j) => h('button.he-cell', {
    class: at && at[0] === r && at[1] === j ? 'on' : '',
    title: statName(c.stat),
    onclick: () => { at = [r, j]; renderGrid(); renderInspector(); },
  },
  h('b', { style: c.color ? { color: c.color } : null }, c.label || statShort(c.stat)),
  h('small', null, c.lo != null && c.hi != null ? `${c.lo}-${c.hi}` : c.stat === 'name' ? 'nick' : ''));
  gridEl.replaceChildren(
    ...l.rows.map((row, r) => h('div.he-row', null,
      h('span.he-rowno', null, r + 1),
      row.map((c, j) => chip(c, r, j)),
      h('button.he-add', {
        title: 'Añadir una celda al final de esta fila',
        onclick: () => {
          row.push(cellOf('vpip'));
          at = [r, row.length - 1];
          changed({ inspector: true });
        },
      }, '+'),
      h('button.x', {
        title: 'Quitar la fila entera',
        onclick: () => {
          l.rows.splice(r, 1);
          at = null;
          changed({ inspector: true });
        },
      }, icon('close')))),
    h('button.he-addrow', {
      onclick: () => {
        l.rows.push([cellOf('vpip')]);
        at = [l.rows.length - 1, 0];
        changed({ inspector: true });
      },
    }, '+ Fila'));
}

/** Las opciones de estadística: datos, derivadas y de base. */
function statOptions(value) {
  const opt = (k, label) => h('option', { value: k, selected: k === value }, label);
  return [
    h('optgroup', { label: 'Datos' }, SPECIAL.map(([k, label]) => opt(k, label))),
    h('optgroup', { label: 'Por posición (derivadas)' }, cfg.stats.map(s => opt(s.id, `${s.short} · ${s.name}`))),
    h('optgroup', { label: 'Estadísticas' }, setup.base.map(([k, label, short]) => opt(k, `${short} · ${label}`))),
  ];
}

function renderInspector() {
  const l = layout();
  const c = at && l.rows[at[0]]?.[at[1]];
  if (!c) {
    inspectorEl.replaceChildren(h('p.faint', null, 'Elige una celda para cambiarla, o añade otra con «+».'));
    return;
  }
  const [r, j] = at;
  const row = l.rows[r];
  const num = (v, set) => h('input', {
    type: 'number', min: 0, max: 1000, step: 1, value: v ?? '',
    oninput: e => { set(e.target.value === '' ? null : Number(e.target.value)); changed({ key: `num${r}.${j}` }); },
  });
  const colorIn = h('input', {
    type: 'color', value: c.color ?? '#ffffff',
    oninput: e => { c.color = e.target.value; changed({ key: `color${r}.${j}` }); paintSwatches(); },
  });
  const swatches = h('div.he-swatches');
  const paintSwatches = () => swatches.replaceChildren(
    ...PALETTE.map(p => h('button', {
      class: c.color === p ? 'on' : '', style: { background: p }, title: p,
      onclick: () => { c.color = p; colorIn.value = p; changed(); paintSwatches(); },
    })),
    h('button.he-byvalue', {
      class: c.color ? '' : 'on',
      title: 'Sin color propio: azul por debajo de lo esperado, verde dentro y rojo por encima',
      onclick: () => { delete c.color; changed(); paintSwatches(); },
    }, 'Según valor'),
    colorIn);
  paintSwatches();
  const groups = [...new Set(l.rows.flat().map(x => x.group).filter(Boolean))];
  const move = (dr, dj) => {
    if (dr === 0) {
      const k = j + dj;
      if (k < 0 || k >= row.length) return;
      [row[j], row[k]] = [row[k], row[j]];
      at = [r, k];
    } else {
      const to = r + dr;
      if (to < 0) return;
      if (to >= l.rows.length) l.rows.push([]);
      row.splice(j, 1);
      const dest = l.rows[to];
      const k = Math.min(j, dest.length);
      dest.splice(k, 0, c);
      at = [to, k];
      if (!row.length) {
        l.rows.splice(r, 1);
        if (to > r) at = [to - 1, k];
      }
    }
    changed({ inspector: true });
  };
  inspectorEl.replaceChildren(
    h('label', null, h('span', null, 'Estadística'), h('select', {
      onchange: e => {
        const was = statShort(c.stat);
        c.stat = e.target.value;
        if (!c.label || c.label === was) c.label = statShort(c.stat);
        changed({ inspector: true });
      },
    }, statOptions(c.stat))),
    h('p.faint.he-desc', null, statName(c.stat)),
    h('label', null, h('span', null, 'Nombre'), h('input', {
      type: 'text', value: c.label ?? '', placeholder: statShort(c.stat), spellcheck: false,
      oninput: e => { c.label = e.target.value; changed({ key: `label${r}.${j}` }); },
    })),
    h('label', null, h('span', null, 'Color'), swatches),
    c.stat !== 'name' && c.stat !== 'hands' && h('label', null, h('span', { title: 'Lo normal en un buen jugador, en %. Fuera de esto, el número lleva una marca.' }, 'Se espera'),
      h('div.he-range', null, num(c.lo, v => { c.lo = v; }), 'a', num(c.hi, v => { c.hi = v; }), '%')),
    h('label', null, h('span', { title: 'Apartado en el desplegable que sale al pulsar el HUD' }, 'Apartado'),
      h('input', { type: 'text', value: c.group ?? '', list: 'he-groups', spellcheck: false, oninput: e => { c.group = e.target.value; changed({ key: `group${r}.${j}` }); } }),
      h('datalist', { id: 'he-groups' }, groups.map(g => h('option', { value: g })))),
    h('div.he-moves', null,
      h('button', { title: 'A la izquierda', onclick: () => move(0, -1) }, '←'),
      h('button', { title: 'A la derecha', onclick: () => move(0, 1) }, '→'),
      h('button', { title: 'A la fila de arriba', onclick: () => move(-1, 0) }, '↑'),
      h('button', { title: 'A la fila de abajo', onclick: () => move(1, 0) }, '↓'),
      h('button.danger', {
        onclick: () => {
          row.splice(j, 1);
          if (!row.length) l.rows.splice(r, 1);
          at = null;
          changed({ inspector: true });
        },
      }, 'Quitar celda')));
}

function schedulePreview() {
  clearTimeout(previewTimer);
  previewTimer = setTimeout(preview, 120);
}

async function preview() {
  const p = state.filter.player;
  previewWho.textContent = p ? `con las manos de ${p.name}` : 'con tus manos (elige un rival en el filtro para verlo con las suyas)';
  try {
    const dto = await call('hud_preview', { layout: layout(), stats: cfg.stats, player: p?.id ?? null, ...savedRange() });
    previewEl.replaceChildren(hudBox(dto, () => {}));
    lastDto = dto;
    renderPlaces();
  } catch (e) {
    previewEl.replaceChildren(h('p.error', null, String(e)));
  }
}

function renderEditor() {
  renderEditorHead();
  editorEl.replaceChildren(
    h('div.he-head', null,
      nameIn,
      h('label.he-check', { title: 'Columnas alineadas, como en PokerTracker. Sin rejilla: líneas con «/»' }, gridIn, 'Rejilla'),
      sizeEl),
    h('div.he-body', null,
      h('div.he-left', null,
        h('span.eq-label', null, 'Celdas, fila a fila'),
        gridEl,
        h('span.eq-label', null, 'Así se ve ', previewWho),
        previewEl),
      h('div.he-right', null, h('span.eq-label', null, 'Celda elegida'), inspectorEl)));
  renderGrid();
  renderInspector();
  schedulePreview();
}

// --- Dónde van los paneles -----------------------------------------------------------

/** La mesa de ejemplo: los paneles de este HUD en cada asiento, para arrastrarlos. */
function renderPlaces() {
  const l = layout();
  l.places ??= {};
  const key = slot => `${seats}:${slot}`;
  const any = Object.keys(l.places).some(k => k.startsWith(`${seats}:`));
  const table = h('div.he-mock');
  const stage = h('div.he-stage', null, table);
  const parts = [h('div.felt')];
  for (let slot = 0; slot < seats; slot++) {
    const angle = Math.PI / 2 + (slot / seats) * 2 * Math.PI;
    const [cx, cy] = [50 + Math.cos(angle) * 40, 50 + Math.sin(angle) * 37];
    parts.push(h('div.he-seat', { style: { left: `${cx}%`, top: `${cy}%` } }, slot === 0 ? 'Tú' : `Asiento ${slot + 1}`));
    if (!lastDto) continue;
    // Como `yap_hud`: abajo, encima del asiento; arriba, debajo. En rejilla, los de los
    // lados hacia fuera.
    const side = lastDto.grid && Math.abs(Math.cos(angle)) > 0.6;
    const above = side ? Math.sin(angle) < 0 : Math.sin(angle) > 0.2;
    const box = hudBox(lastDto, () => {});
    box.classList.add(above ? 'up' : 'down');
    box.style.left = `${cx}%`;
    box.style.top = `${cy + (above ? -5 : 5)}%`;
    const [x, y] = l.places[key(slot)] ?? [0, 0];
    box.style.setProperty('--dx', x);
    box.style.setProperty('--dy', y);
    box.title = 'Arrastra el panel adonde quieras que salga · doble clic: a su sitio';
    box.addEventListener('dblclick', () => {
      delete l.places[key(slot)];
      changed();
      renderPlaces();
    });
    box.addEventListener('pointerdown', e => {
      if (e.button !== 0) return;
      e.preventDefault();
      const t = table.getBoundingClientRect();
      const s = stage.getBoundingClientRect();
      const b = box.getBoundingClientRect();
      const [sx, sy] = [e.clientX, e.clientY];
      // Puede salirse de la mesa tanto como mide él mismo, como en las mesas.
      const fit = (v, lo, hi) => Math.max(Math.min(lo, 0), Math.min(Math.max(hi, 0), v));
      const lo = [Math.max(t.left - b.width, s.left) - b.left, Math.max(t.top - b.height, s.top) - b.top];
      const hi = [Math.min(t.right, s.right - b.width) - b.left, Math.min(t.bottom, s.bottom - b.height) - b.top];
      let at = [x, y];
      box.classList.add('dragging');
      const move = m => {
        const dx = fit(m.clientX - sx, lo[0], hi[0]);
        const dy = fit(m.clientY - sy, lo[1], hi[1]);
        at = [Math.round((x + (dx / t.width) * 100) * 10) / 10, Math.round((y + (dy / t.height) * 100) * 10) / 10];
        box.style.setProperty('--dx', at[0]);
        box.style.setProperty('--dy', at[1]);
      };
      const up = () => {
        removeEventListener('pointermove', move);
        removeEventListener('pointerup', up);
        box.classList.remove('dragging');
        if (at[0] === x && at[1] === y) return;
        if (at[0] || at[1]) l.places[key(slot)] = at;
        else delete l.places[key(slot)];
        changed();
      };
      addEventListener('pointermove', move);
      addEventListener('pointerup', up);
    });
    parts.push(box);
  }
  table.replaceChildren(...parts);
  placesEl.replaceChildren(
    h('div.he-head', null, h('h3', null, 'Dónde salen los paneles'),
      h('div.segment', null, [2, 6, 9].map(n => h('button', {
        class: n === seats ? 'on' : '', title: `Mesas de ${n} asientos`,
        onclick: () => { seats = n; renderPlaces(); },
      }, `${n} asientos`))),
      h('button', {
        disabled: !any, title: 'Todos los paneles de estas mesas, a su sitio de siempre',
        onclick: () => {
          for (const k of Object.keys(l.places)) if (k.startsWith(`${seats}:`)) delete l.places[k];
          changed();
          renderPlaces();
        },
      }, 'Todos a su sitio')),
    h('p.faint', null, `Arrastra los paneles de «${l.name}». Así saldrán cada vez que se abra una mesa o un reproductor con este HUD en uso. Lo que muevas en una mesa abierta solo dura hasta que se cierre.`),
    stage);
}

// --- Estadísticas derivadas -----------------------------------------------------------

function chips(list, extra) {
  const all = [...POS, ...(extra ? [extra] : [])];
  return h('div.he-chips', null, all.map(([label, ps]) => {
    const on = ps.every(p => list.includes(p));
    return h('button', {
      class: on ? 'on' : '',
      onclick: () => {
        const set = new Set(list);
        for (const p of ps) (on ? set.delete(p) : set.add(p));
        list.splice(0, list.length, ...[...set].sort((a, b) => a - b));
        renderStats();
      },
    }, label);
  }));
}

const posText = (list, none) => (!list.length ? 'todas' : POS.filter(([, ps]) => ps.some(p => list.includes(p))).map(x => x[0]).concat(none && list.includes(NONE) ? ['nadie'] : []).join(', '));

function renderStats() {
  const baseName = k => setup.base.find(b => b[0] === k)?.[2] ?? k;
  const form = () => {
    const d = draft;
    const save = () => {
      if (!d.short.trim()) return;
      const i = cfg.stats.findIndex(s => s.id === d.id);
      if (i >= 0) cfg.stats[i] = d;
      else cfg.stats.push(d);
      draft = null;
      changed({ inspector: true });
      renderStats();
    };
    return h('div.he-form', null,
      h('label', null, h('span', null, 'Nombre corto'), h('input', { type: 'text', value: d.short, placeholder: '3B BB vs CO', oninput: e => { d.short = e.target.value; } })),
      h('label', null, h('span', null, 'Descripción'), h('input', { type: 'text', value: d.name, placeholder: '3-bet en la BB contra el CO', oninput: e => { d.name = e.target.value; } })),
      h('label', null, h('span', null, 'Estadística'), h('select', { onchange: e => { d.base = e.target.value; } },
        setup.base.map(([k, label, short]) => h('option', { value: k, selected: k === d.base }, `${short} · ${label}`)))),
      h('label', null, h('span', { title: 'Solo las manos en que el jugador está en estas posiciones. Ninguna: todas.' }, 'Si juega en'), chips(d.positions)),
      h('label', null, h('span', { title: 'Solo si quien entró primero en el bote (subiendo o con limp) estaba en estas posiciones. Ninguna: cualquiera.' }, 'Contra quien abre en'), chips(d.vs, ['Nadie', [NONE]])),
      h('div.he-moves', null,
        h('button.primary', { onclick: save }, 'Guardar'),
        h('button', { onclick: () => { draft = null; renderStats(); } }, 'Cancelar')));
  };
  const row = s => h('tr', null,
    h('td', null, h('b', null, s.short)),
    h('td.he-wrap', null, s.name),
    h('td', null, baseName(s.base)),
    h('td', null, posText(s.positions)),
    h('td', null, posText(s.vs, true)),
    h('td', null,
      h('button.he-link', { onclick: () => { draft = structuredClone(s); renderStats(); } }, 'Cambiar'),
      s.builtin ? h('small.faint', { title: 'De serie: no se puede borrar' }, ' de serie') : h('button.he-link', {
        onclick: () => {
          cfg.stats = cfg.stats.filter(x => x.id !== s.id);
          changed({ inspector: true });
          renderStats();
        },
      }, 'Borrar')));
  statsEl.replaceChildren(
    h('div.he-head', null, h('h3', null, 'Estadísticas por posición'),
      h('button.primary', {
        onclick: () => {
          draft = { id: newId('st'), short: '', name: '', base: '3bet', positions: [], vs: [], builtin: false };
          renderStats();
        },
      }, '+ Nueva estadística')),
    h('p.faint', null, 'Una estadística de la lista, solo cuando el jugador está en unas posiciones y quien abrió el bote en otras. Por ejemplo, «3-bet» en BB contra CO. Aparecen al elegir la estadística de una celda.'),
    draft ? form() : h('span'),
    h('div.he-table', null, h('table', null,
      h('thead', null, h('tr', null, ['Nombre', 'Qué es', 'Estadística', 'Juega en', 'Contra', ''].map(t => h('th', null, t)))),
      h('tbody', null, cfg.stats.map(row)))));
}

function renderAll() {
  renderList();
  renderEditor();
  renderStats();
}

export const hudView = {
  el,
  async refresh() {
    setup = await call('hud_config');
    // Lo que no se ha guardado sigue ahí al volver a esta pantalla.
    if (!cfg || !dirty()) {
      cfg = structuredClone(setup.config);
      savedJson = JSON.stringify(cfg);
      history = [savedJson];
      now = 0;
      lastKey = '';
    }
    if (!cfg.layouts.some(l => l.id === sel)) sel = cfg.active;
    renderAll();
    paintSave();
  },
  look() {
    if (cfg) schedulePreview();
  },
  time: () => null,
};
