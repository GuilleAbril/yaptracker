// Importar manos: carpetas recordadas, archivos sueltos y arrastrar a la ventana; y
// «Mientras juegas»: las salas cuyas manos entran en directo y cuyas mesas llevan HUD.

import { h, icon } from './dom.js';
import { num } from './format.js';
import { call, on, set, state } from './store.js';

const drop = h('div.card.drop');
const folders = h('div.folders');
const result = h('div.result');
const liveCard = h('div.card.playing');
const el = h('div.import', null, drop, result, liveCard,
  h('div.card', null, h('h3', null, 'Carpetas para importar'), folders));

let busy = false;

/** Importa unas rutas o, sin ninguna, las carpetas recordadas. */
async function run(paths) {
  if (busy) return;
  busy = true;
  render();
  const count = h('b');
  result.replaceChildren(h('div.card', null, h('div.progress'), h('p', null, 'Importando… ', count)));
  const stop = await on('import-progress', ([added, repeated]) => {
    count.textContent = `${num(added)} manos nuevas, ${num(repeated)} repetidas`;
  });
  try {
    report(await call('import', { paths }));
    set({ boot: await call('boot') }, 'data');
  } catch (e) {
    result.replaceChildren(h('div.card', null, h('p.error', null, String(e))));
  }
  stop();
  busy = false;
  render();
}

function report(r) {
  const lost = r.errors.reduce((a, e) => a + e[1], 0);
  result.replaceChildren(h('div.card', null,
    h('h3', null, r.added ? `${num(r.added)} manos nuevas en ${num(r.ms / 1000, 2)} s` : 'No hay manos nuevas'),
    h('p', null, `${num(r.files)} archivos, ${num(r.unchanged)} sin cambios desde la última vez, ${num(r.duplicates)} manos que ya estaban.`),
    lost > 0 && [
      h('h4', null, `${num(lost)} manos descartadas`),
      h('table', null, h('tbody', null, r.errors.map(([why, n]) => h('tr', null, h('td', null, why), h('td', null, num(n)))))),
      h('details.raw', null, h('summary', null, 'Ver algunas'),
        r.samples.map(([why, text]) => [h('h4', null, why), h('pre', null, text)])),
    ]));
}

async function choose(folder) {
  const paths = await call('pick', { folder });
  if (paths.length) run(paths);
}

async function forget(path) {
  await call('forget_source', { path });
  set({ boot: await call('boot') }, 'look');
  render();
}

function render() {
  const { sources, hands, dir } = state.boot;
  drop.replaceChildren(
    icon('import'),
    h('h2', null, hands ? 'Importar manos' : 'Empieza importando tus manos'),
    h('p', null, 'Arrastra aquí carpetas, historiales de 888poker, partypoker, PokerStars o Winamax, o una copia de seguridad de PokerTracker 4 (.zip).'),
    h('div.buttons', null,
      h('button.primary', { disabled: busy, onclick: () => choose(true) }, 'Elegir carpeta'),
      h('button', { disabled: busy, onclick: () => choose(false) }, 'Elegir archivos')),
    h('small', null, `${num(hands)} manos guardadas en ${dir}. Los archivos originales no se tocan.`),
  );
  const folder = path => h('div.folder', null, icon('folder'), h('span', null, path), h('button.x', {
    title: 'Dejar de mirar esta carpeta. Las manos importadas se quedan.',
    disabled: busy, onclick: () => forget(path),
  }, icon('close')));
  folders.replaceChildren(...(sources.length
    ? [
      h('p.faint', null, 'Copias, PokerTracker, descargas… Se leen al pulsar «Buscar manos nuevas» (también las salas de «Mientras juegas») y al encenderlo; no se vigilan.'),
      ...sources.map(folder),
      h('button.primary', { disabled: busy, onclick: () => run([]) }, 'Buscar manos nuevas'),
    ]
    : [
      h('p', null, 'Las carpetas que importes se quedan aquí para buscar manos nuevas con un clic.'),
      // `replaceChildren` escribiría «false»: sin salas marcadas no se pone nada.
      ...(state.boot.rooms_on > 0
        ? [h('button.primary', { disabled: busy, onclick: () => run([]) }, 'Buscar manos nuevas')] : []),
    ]));
  renderLive();
}

// --- Mientras juegas ---------------------------------------------------------------

/** Cómo está cada sala (lo pide cada pocos segundos mientras se ve la pantalla). */
let rooms = null;
let hudName = '';
let polling = 0;

async function loadRooms() {
  try {
    rooms = await call('rooms');
  } catch (e) {
    rooms = [];
  }
  renderLive();
}

/** Cuánto hace de un momento (segundos desde 1970, hora de verdad). */
function ago(t) {
  const s = Math.max(0, Date.now() / 1000 - t);
  if (s < 60) return `hace ${Math.round(s)} s`;
  if (s < 3600) return `hace ${Math.round(s / 60)} min`;
  if (s < 86400) return `hace ${Math.round(s / 3600)} h`;
  return 'el ' + new Date(t * 1000).toLocaleString('es-ES', { day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' });
}

async function setLive(on) {
  state.boot.live = await call('set_live', { on });
  set({}, 'look');
  setTimeout(loadRooms, 300);
}

async function setRoom(site, patch) {
  rooms = await call('room_set', { site, ...patch });
  state.boot = await call('boot');
  set({}, 'look');
}

async function chooseRoomFolder(site) {
  const [folder] = await call('pick', { folder: true });
  if (folder) await setRoom(site, { folder });
}

function roomLine(r) {
  const live = state.boot.live;
  let status;
  let warn = false;
  if (!r.folder) {
    status = 'No se encuentra dónde guarda los historiales. Elige la carpeta con «Cambiar».';
    warn = r.on;
  } else if (!r.exists) {
    status = 'La carpeta ya no está. Elige otra con «Cambiar».';
    warn = r.on;
  } else {
    const last = r.last ? `última mano ${ago(r.last)}` : 'aún sin manos';
    if (!r.on) status = `Sin marcar: ni se vigila ni lleva HUD · ${num(r.files)} historiales, ${last}`;
    else if (r.watching) status = `Vigilando · ${last} · ${r.tables === 1 ? '1 mesa' : `${num(r.tables)} mesas`} con HUD`;
    else status = `Se vigilará al encender «Mientras juegas» · ${last}`;
  }
  return h('div.room', { class: r.on ? 'on' : '' },
    h('label.room-name', null,
      h('input', { type: 'checkbox', checked: r.on, onchange: e => setRoom(r.site, { on: e.target.checked }) }),
      h('b', null, r.name)),
    h('div.room-body', null,
      h('div.room-folder', null,
        h('span', { title: r.folder ?? '' }, r.folder ?? 'Sin carpeta'),
        h('button.he-link', { onclick: () => chooseRoomFolder(r.site) }, 'Cambiar')),
      h('div.room-status', { class: warn ? 'bad' : r.watching ? 'up' : '' },
        r.watching && h('i.dot'), status),
      r.detected && h('div.room-status', null, `Hay historiales más recientes en ${r.detected}. `,
        h('button.he-link', { onclick: () => setRoom(r.site, { folder: r.detected }) }, 'Usar esa'))));
}

function renderLive() {
  if (!state.boot) return;
  const on = state.boot.live;
  const any = state.boot.rooms_on > 0;
  liveCard.replaceChildren(
    h('div.playing-head', null,
      h('div', null,
        h('h3', null, 'Mientras juegas'),
        h('p.faint', null, 'Las manos de las salas marcadas entran en cuanto acaban y sus mesas llevan el HUD. Es lo mismo que el punto «En directo» de abajo a la izquierda.')),
      h('button.switch', {
        role: 'switch', 'aria-checked': String(on), class: on ? 'on' : '',
        disabled: !any && !on,
        title: !any && !on ? 'Marca antes alguna sala con su carpeta' : on ? 'Apagarlo' : 'Encenderlo',
        onclick: () => setLive(!on),
      }, h('i'), on ? 'Encendido' : 'Apagado')),
    h('div.rooms', null, rooms ? rooms.map(roomLine) : h('p.faint', null, 'Buscando las salas…')),
    h('div.playing-foot', null,
      h('label', null,
        h('input', {
          type: 'checkbox', checked: !!state.boot.live_at_start,
          onchange: async e => { await call('live_at_start', { on: e.target.checked }); state.boot.live_at_start = e.target.checked; },
        }),
        'Encenderlo al abrir YAPTracker'),
      h('span.faint', null, 'HUD en las mesas: ', h('b', null, hudName || '…'), ' (',
        h('button.he-link', { onclick: () => set({ view: 'hud' }, 'view') }, 'cambiarlo'), ')')),
  );
}

async function loadHudName() {
  try {
    const { config } = await call('hud_config');
    hudName = config.layouts.find(l => l.id === config.active)?.name ?? '';
  } catch {
    hudName = '';
  }
  renderLive();
}

/** Mientras se ve la pantalla, el estado de las salas cada pocos segundos. */
function poll() {
  clearInterval(polling);
  loadRooms();
  loadHudName();
  polling = setInterval(() => {
    if (!el.isConnected) {
      clearInterval(polling);
      polling = 0;
      return;
    }
    if (!document.hidden) loadRooms();
  }, 3000);
}

const hover = yes => () => document.body.classList.toggle('dropping', yes);
on('tauri://drag-enter', hover(true));
on('tauri://drag-leave', hover(false));
on('tauri://drag-drop', ({ paths }) => {
  hover(false)();
  if (!paths?.length || busy || !state.boot) return;
  set({ view: 'import' }, 'view');
  run(paths);
});

export const importer = {
  el,
  refresh() {
    render();
    poll();
  },
  look() {
    render();
    if (!polling) poll();
    else loadRooms();
  },
  time: () => null,
  /** La base era de una versión anterior y se ha apartado: se vuelve a importar todo
   * lo que tenía. */
  async reimport(paths) {
    const note = h('div.card', null, h('h3', null, 'Base de datos de una versión anterior'),
      h('p', null, `Esta versión guarda las manos de otra manera. La base antigua está apartada (sin borrar) en ${state.boot.dir}, en la carpeta «formato-…», y se vuelven a importar los ${num(paths.length)} archivos que tenía.`));
    el.prepend(note);
    await run(paths);
  },
};
