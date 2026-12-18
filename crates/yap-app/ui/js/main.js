// Arranque, navegación y teclado.

import { h, hideTip, icon } from './dom.js';
import { renderFilters } from './filters.js';
import { num } from './format.js';
import { hands } from './hands.js';
import { hudView } from './hudedit.js';
import { importer } from './importer.js';
import { players } from './players.js';
import { adopt, call, checkPlayer, loadNotes, on, onChange, onNote, set, state, upgradeFilter } from './store.js';
import { summary } from './summary.js';
import { current } from './window.js';

/** Calculadora de equity: cada vez, una ventana nueva. */
const newEquity = () => call('open_window', { kind: 'equity', init: null });

// Pantallas, o lo que hace el botón si no es una pantalla.
const VIEWS = {
  summary: ['Resumen', 'chart', summary],
  hands: ['Manos', 'hands', hands],
  players: ['Rivales', 'players', players],
  equity: ['Equity', 'equity', newEquity],
  hud: ['HUD', 'hud', hudView],
  import: ['Importar', 'import', importer],
};
/** Pantallas que sirven sin manos importadas. */
const NO_DATA = ['equity', 'hud', 'import'];
const nav = document.getElementById('nav');
const place = document.getElementById('view');
const live = h('button.live');
/** Lo último que ha llegado en directo, o el error si la importación ha fallado. */
let lastLive = null;
let liveError = null;

function renderLive() {
  const on = state.boot.live;
  live.hidden = !state.boot.rooms_on && !on;
  live.classList.toggle('on', on);
  live.classList.toggle('bad', on && !!liveError);
  live.replaceChildren(h('i'), liveError && on ? 'Error' : 'En directo');
  live.title = !on
    ? 'Mientras juegas: apagado. Enciéndelo al jugar: las manos nuevas de las salas marcadas en «Importar» entran solas en cuanto acaban y sale el HUD en sus mesas.'
    : liveError
      ? `No se han podido importar las últimas manos: ${liveError}`
      : lastLive
        ? `Encendido. Última: ${num(lastLive.added)} ${lastLive.added === 1 ? 'mano' : 'manos'} a las ${new Date().toLocaleTimeString('es-ES')}. Clic para apagarlo.`
        : 'Encendido: las manos nuevas entran solas mientras juegas y sale el HUD en las mesas. Clic para apagarlo.';
}
live.addEventListener('click', async () => {
  state.boot.live = await call('set_live', { on: !state.boot.live });
  liveError = null;
  // Para que «Importar», si se está viendo, lo enseñe también.
  set({}, 'look');
});

const dark = matchMedia('(prefers-color-scheme: dark)');
const theme = () => state.theme ?? (dark.matches ? 'dark' : 'light');

function renderNav() {
  document.documentElement.dataset.theme = theme();
  nav.replaceChildren(
    ...Object.entries(VIEWS).map(([k, [label, pic, what]]) => h('button', {
      class: state.view === k ? 'on' : '', 'aria-current': state.view === k ? 'page' : null,
      disabled: !state.boot.hands && !NO_DATA.includes(k),
      title: typeof what === 'function' ? 'Abre una calculadora nueva en otra ventana' : null,
      onclick: () => (typeof what === 'function' ? what() : set({ view: k }, 'view')),
    }, icon(pic), label)),
    h('div.space'),
    live,
    h('button', {
      title: 'Cambiar entre claro y oscuro',
      onclick: () => set({ theme: theme() === 'dark' ? 'light' : 'dark' }, 'look'),
    }, icon('theme'), 'Tema'),
  );
}

/** Con qué filtro y qué datos se hizo la última consulta de cada pantalla. */
const asked = new Map();
let generation = 0;

async function show() {
  if (typeof VIEWS[state.view]?.[2] !== 'object') state.view = 'summary';
  const view = VIEWS[state.view][2];
  if (place.firstChild !== view.el) place.replaceChildren(view.el);
  const key = generation + JSON.stringify(state.filter);
  try {
    if (asked.get(view) === key) view.look();
    else {
      asked.set(view, key);
      await view.refresh();
    }
  } catch (e) {
    asked.delete(view);
    place.replaceChildren(h('p.error', null, String(e)));
  }
}

onChange(what => {
  hideTip();
  if (what === 'data' || what === 'live') generation++;
  renderNav();
  renderLive();
  renderFilters();
  // En la lista de manos no se recarga sola: se perdería la mano que se está mirando.
  if (what === 'live' && state.view === 'hands') hands.fresh(lastLive.added);
  else show();
});

on('hands-added', async a => {
  lastLive = a;
  liveError = null;
  if (a.added) {
    state.boot = await call('boot');
    set({}, 'live');
  } else renderLive();
  live.classList.remove('pulse');
  void live.offsetWidth; // para que la animación vuelva a empezar
  live.classList.add('pulse');
});
on('live-error', e => {
  liveError = e;
  renderLive();
});
dark.addEventListener('change', () => state.boot && set({}, 'look'));
// Lo que cambian las ventanas aparte (tema, unidad, HUD del reproductor…).
addEventListener('storage', e => e.key === 'yap' && state.boot && adopt(e.newValue) && set({}, 'look'));
// Desde un reproductor en su ventana: ver las estadísticas de un jugador.
on('show-player', p => {
  set({ view: 'summary', filter: { ...state.filter, player: p } }, 'view');
  current.unminimize();
  current.setFocus();
});

// Una nota escrita desde una mesa o un reproductor.
onNote(n => {
  if (!state.boot) return;
  hands.noteChanged(n);
  set({}, 'look');
});

document.addEventListener('keydown', e => {
  if (!state.boot || e.ctrlKey || e.altKey || e.target.matches('input:not([type=range]), select')) return;
  // Espacio e Intro sobre un botón son para el botón; en un desplegable abierto, todo
  // es suyo.
  if ((e.key === ' ' || e.key === 'Enter') && e.target.matches('button, summary')) return;
  if (e.target.closest('.panel')) return;
  const tab = Object.keys(VIEWS)[Number(e.key) - 1];
  if (tab && typeof VIEWS[tab][2] === 'function') VIEWS[tab][2]();
  else if (tab && (state.boot.hands || NO_DATA.includes(tab))) set({ view: tab }, 'view');
  else if (!VIEWS[state.view][2].key?.(e)) return;
  e.preventDefault();
});

try {
  document.documentElement.dataset.theme = theme();
  state.boot = await call('boot');
  const reimport = state.boot.reimport ? await call('take_reimport') : [];
  upgradeFilter();
  await checkPlayer();
  await loadNotes();
  if (!state.boot.hands || reimport.length) state.view = 'import';
  renderNav();
  renderLive();
  renderFilters();
  await show();
  if (reimport.length) await importer.reimport(reimport);
} catch (e) {
  place.replaceChildren(h('div.card.fatal', null, h('h2', null, 'No se ha podido abrir la base de datos'), h('p.error', null, String(e))));
}
