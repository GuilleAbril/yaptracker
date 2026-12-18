// La barra de filtros. Está encima de todas las pantallas y vale para todas. Debajo, en
// el resumen y en la lista de manos, lo que tiene que cumplir algún rival de la mesa.
//
// Los desplegables se manejan también con el teclado: las flechas recorren las opciones
// (sin llegar a la lista de manos), Intro o espacio eligen y Escape cierra.

import { play, plays } from './catalog.js';
import { h, icon } from './dom.js';
import { day, limit, num, tourney } from './format.js';
import { PRESETS, call, emptyFilter, emptyVillain, hasVillain, query, range, set, setFilter, state } from './store.js';

const GAMES = { cash: 'Cash', regular: 'Mesas normales', snap: 'Snap, Zoom…', tourney: 'Torneos' };
const POSITIONS = [3, 2, 1, 0, 8, 9]; // UTG, MP, CO, BTN, SB, BB

let close = () => {};
document.addEventListener('pointerdown', e => {
  if (!e.target.closest('.menu')) close();
});
document.addEventListener('keydown', e => {
  if (e.key === 'Escape') close();
});

/** Botón que abre un panel. `build` crea el contenido cada vez que se abre. */
function menu(label, value, build, normal = 'Todo', title = null) {
  const open = () => {
    close();
    const panel = h('div.panel', null, build());
    box.append(panel);
    box.classList.add('open');
    button.setAttribute('aria-expanded', 'true');
    keyboard(panel, button);
    close = () => {
      const inside = panel.contains(document.activeElement);
      panel.remove();
      box.classList.remove('open');
      button.removeAttribute('aria-expanded');
      close = () => {};
      if (stale) renderFilters();
      else if (inside) button.focus();
    };
    // Empieza en el buscador, si lo hay, o en lo elegido.
    const first = panel.querySelector('input[type=search]') ?? panel.querySelector('.option.on') ?? panel.querySelector('.option');
    first?.focus();
    first?.scrollIntoView?.({ block: 'nearest' });
  };
  const button = h('button.filter', {
    class: value && value !== normal ? 'on' : '',
    title,
    'aria-haspopup': 'true',
    onclick() {
      if (box.classList.contains('open')) close();
      else open();
    },
    onkeydown(e) {
      if (e.key !== 'ArrowDown' || box.classList.contains('open')) return;
      e.preventDefault();
      e.stopPropagation();
      open();
    },
  }, h('small', null, label), h('span', null, value || normal), icon('down'));
  const box = h('div.menu', null, button);
  return box;
}

/** Flechas, Inicio, Fin y Av Pág / Re Pág entre las opciones de un panel abierto. */
function keyboard(panel, button) {
  panel.addEventListener('keydown', e => {
    const search = panel.querySelector('input[type=search]');
    // Las fechas usan las flechas para cambiar el día.
    if (e.target.matches('input:not([type=search])')) return;
    const opts = [...panel.querySelectorAll('.option')].filter(o => !o.hidden);
    const i = opts.indexOf(document.activeElement);
    const go = j => {
      const o = opts[Math.max(0, Math.min(j, opts.length - 1))];
      o?.focus();
      o?.scrollIntoView({ block: 'nearest' });
    };
    const inSearch = e.target === search;
    switch (e.key) {
      case 'ArrowDown': go(i + 1); break;
      case 'ArrowUp': if (i <= 0 && search) search.focus(); else go(i - 1); break;
      case 'PageDown': go(i + 10); break;
      case 'PageUp': go(i - 10); break;
      case 'Home': if (inSearch) return; go(0); break;
      case 'End': if (inSearch) return; go(opts.length - 1); break;
      case 'Escape': close(); button.focus(); break;
      case 'Enter':
        // En el buscador, la primera que queda; en una opción, la propia opción.
        if (inSearch) opts[0]?.click();
        else {
          e.stopPropagation();
          return;
        }
        break;
      case ' ': e.stopPropagation(); return;
      default: return;
    }
    e.preventDefault();
    e.stopPropagation();
  });
}

const option = (label, on, onclick, title = null) =>
  h('button.option', { class: on ? 'on' : '', 'aria-pressed': String(on), onclick, title }, label);

/** Lista de la que se elige una opción; se cierra al elegir. */
const single = (options, current, pick) =>
  options.map(([v, label]) => option(label, v === current, () => { close(); pick(v); }));

/**
 * Lista de la que se eligen varias; se aplican al momento sin cerrar el panel.
 * `options`: [valor, texto, ayuda]; `get` y `put` leen y cambian lo elegido; `shown`
 * es lo que pone el botón.
 */
function multiple(options, get, put, shown) {
  return options.map(([v, label, title]) => {
    const el = option(label, get().includes(v), () => {
      const now = get();
      const next = now.includes(v) ? now.filter(x => x !== v) : [...now, v];
      keep = true;
      put(next);
      keep = false;
      el.classList.toggle('on', next.includes(v));
      el.setAttribute('aria-pressed', String(next.includes(v)));
      const b = bar.querySelector('.menu.open .filter');
      b.querySelector('span').textContent = shown() || 'Todo';
      b.classList.toggle('on', next.length > 0);
    }, title);
    return el;
  });
}
let keep = false; // no rehacer la barra mientras hay un panel abierto
let stale = false; // quedó pendiente rehacerla

/** Lo elegido de un filtro, con el texto de cada opción. */
const names = (key, options) =>
  options.filter(([v]) => state.filter[key].includes(v)).map(o => o[1]).join(', ');

const playNames = keys => keys.map(k => play(k)?.short).filter(Boolean).join(', ');

/** Jugadas: abreviatura de los HUD, descripción al pasar el ratón, por apartados y con
 * un buscador (hay casi cien). */
function playList(get, put) {
  const list = plays();
  const items = multiple(list.map(e => [e.key, e.short, e.name]), get, put, () => playNames(get()));
  const rows = [];
  let group = null;
  list.forEach((e, i) => {
    if (e.group !== group) {
      group = e.group;
      rows.push(h('div.group-title', null, group));
    }
    items[i].dataset.find = `${e.short} ${e.name}`.toLowerCase();
    rows.push(items[i]);
  });
  const none = h('p.faint.none', { hidden: true }, 'Ninguna');
  const search = h('input', {
    type: 'search', placeholder: 'Buscar', 'aria-label': 'Buscar jugada', spellcheck: false,
    oninput() {
      const words = search.value.toLowerCase().split(/\s+/).filter(Boolean);
      let title = null;
      let any = false;
      let shownInGroup = false;
      const end = () => { if (title) title.hidden = !shownInGroup; };
      for (const el of rows) {
        if (el.classList.contains('group-title')) {
          end();
          title = el;
          shownInGroup = false;
          continue;
        }
        const ok = words.every(w => el.dataset.find.includes(w));
        el.hidden = !ok;
        shownInGroup ||= ok;
        any ||= ok;
      }
      end();
      none.hidden = any;
    },
  });
  return [h('div.find', null, search), h('div.scroll.plays', null, rows, none)];
}

function dates() {
  const iso = t => new Date(t * 1000).toISOString().slice(0, 10);
  const [from, to] = range();
  const a = h('input', { type: 'date', value: iso(from || state.boot.first) });
  const b = h('input', { type: 'date', value: iso(Math.min(to, state.boot.last)) });
  const apply = () => {
    const [f, t] = [a, b].map(x => Date.parse(x.value) / 1000);
    if (!(f <= t)) return;
    close();
    setFilter({ preset: 'custom', from: f, to: t + 86399 });
  };
  return [
    single(Object.entries(PRESETS).map(([k, v]) => [k, v[0]]), state.filter.preset, preset => setFilter({ preset })),
    h('div.dates', null, a, h('span', null, 'a'), b, h('button.primary', { onclick: apply }, 'Aplicar')),
  ];
}

function dateLabel() {
  const f = state.filter;
  if (f.preset === 'all') return '';
  return PRESETS[f.preset]?.[0] ?? (f.to - f.from < 86400 ? day(f.from) : `${day(f.from)} – ${day(f.to)}`);
}

/** Buscar un rival por su nick entre los que han jugado con el filtro de ahora. */
function villainSearch() {
  const v = state.filter.villain;
  const site = id => state.boot.sites.find(s => s[0] === id)?.[1];
  const results = h('div.scroll');
  let asked = 0;
  let timer = 0;
  const pick = p => {
    close();
    setFilter({ villain: { ...state.filter.villain, player: p } });
  };
  const load = async () => {
    const id = ++asked;
    // Con las fechas, el juego, la sala, el límite y la mesa del filtro; lo que hizo
    // el jugador y dónde estaba es suyo, no del rival.
    const filter = { ...query(), positions: [], did: [], did_at: [], villain: null };
    const d = await call('players', {
      filter, sort: 'hands', desc: true, search: search.value, minHands: 1, from: 0, count: 40,
    });
    if (id !== asked) return;
    const focused = results.contains(document.activeElement);
    results.replaceChildren(...[
      v.player && option('Cualquier rival', false, () => pick(null)),
      ...d.rows.map(p => option(
        [p.name, h('small.faint', null, ` · ${num(p.hands)} ${p.hands === 1 ? 'mano' : 'manos'}${state.boot.sites.length > 1 ? ` · ${site(p.site)}` : ''}`)],
        v.player?.id === p.id,
        () => pick({ id: p.id, name: p.name, site: p.site }),
        p.name)),
      !d.rows.length && h('p.faint.none', null, 'Nadie con ese nick'),
    ].filter(Boolean));
    if (focused) results.querySelector('.option')?.focus();
  };
  const search = h('input', {
    type: 'search', placeholder: 'Nick del rival', 'aria-label': 'Nick del rival', spellcheck: false,
    oninput() {
      clearTimeout(timer);
      timer = setTimeout(load, 120);
    },
  });
  load();
  return [h('div.find', null, search), results];
}

const bar = document.getElementById('filters');

export function renderFilters() {
  stale = keep;
  if (keep) return;
  const { boot, filter: f, unit, view } = state;
  bar.hidden = view === 'import' || view === 'equity' || !boot;
  if (bar.hidden) return;
  const limits = boot.limits[tourney() ? 1 : 0].map(bb => [bb, limit(bb)]);
  const positions = POSITIONS.map(p => [p, boot.positions[p]]);
  const sizes = [2, 3, 4, 5, 6].map(n => [n, n === 2 ? 'Mano a mano' : `${n} jugadores`]);
  const me = boot.heroes.map(p => p.name).join(' + ');
  const site = id => boot.sites.find(s => s[0] === id)?.[1];
  const list = key => [() => state.filter[key], next => setFilter({ [key]: next })];
  const several = (label, key, options) =>
    menu(label, names(key, options), () => multiple(options, ...list(key), () => names(key, options)));

  const who = view === 'players' ? null
    : f.player && !boot.heroes.some(p => p.id === f.player.id)
      ? h('div.who', null, h('small', null, `Rival · ${site(f.player.site)}`), h('b', null, f.player.name),
        h('button.x', { title: 'Volver a tus resultados', onclick: () => setFilter({ player: null }) }, icon('close')))
      : boot.heroes.length > 1
        ? menu('Jugador', f.player?.name ?? `Tú: ${me}`, () => single(
          [[null, 'Todas tus cuentas'], ...boot.heroes.map(p => [p.id, `${p.name} · ${site(p.site)}`])],
          f.player?.id ?? null,
          id => setFilter({ player: boot.heroes.find(p => p.id === id) ?? null })), `Tú: ${me}`)
        : h('div.who', null, h('small', null, 'Jugador'), h('b', null, me));

  const { player, game, ...rest } = f;
  const { player: _, game: __, ...blank } = emptyFilter();
  const dirty = JSON.stringify(rest) !== JSON.stringify(blank) || game !== 'cash';

  bar.replaceChildren(...[
    who,
    menu('Fechas', dateLabel(), dates, PRESETS.all[0]),
    menu('Juego', GAMES[f.game], () => single(Object.entries(GAMES), f.game, game => setFilter({ game, limits: [] })), GAMES.cash),
    boot.sites.length > 1 && menu('Sala', f.site && site(f.site), () =>
      single([[null, 'Todas'], ...boot.sites], f.site, site => setFilter({ site }))),
    several('Límite', 'limits', limits),
    several('Posición', 'positions', positions),
    several('Mesa', 'sizes', sizes),
    menu('Jugada', playNames(f.did), () => playList(...list('did')), 'Todo', 'Lo que hizo el jugador en la mano'),
    dirty && h('button.clear', { onclick: () => setFilter({ ...emptyFilter(), player: f.player }) }, 'Quitar filtros'),
    h('div.segment', { role: 'group', 'aria-label': 'Unidad' },
      [['money', tourney() ? 'Fichas' : '€'], ['bb', 'bb']].map(([u, label]) =>
        h('button', { class: unit === u ? 'on' : '', 'aria-pressed': String(unit === u), onclick: () => set({ unit: u }, 'look') }, label))),
    ...(view === 'summary' || view === 'hands' ? villainRow(positions) : []),
  ].filter(Boolean));
}

/** Segunda fila: manos en que algún rival (uno concreto o cualquiera) estaba en unas
 * posiciones o hizo unas jugadas. */
function villainRow(positions) {
  const v = state.filter.villain;
  const put = patch => setFilter({ villain: { ...state.filter.villain, ...patch } });
  const field = key => [() => state.filter.villain[key], next => put({ [key]: next })];
  const posNames = () => positions.filter(([p]) => state.filter.villain.positions.includes(p)).map(o => o[1]).join(', ');
  return [
    h('div.break'),
    h('span.row-label', { title: 'Solo las manos en que algún rival de la mesa cumple esto' }, 'Contra'),
    menu('Rival', v.player?.name, villainSearch, 'Cualquiera', 'Un rival concreto, buscándolo por su nick'),
    menu('Su posición', posNames(), () => multiple(positions, ...field('positions'), posNames), 'Todo', 'Dónde estaba sentado el rival'),
    menu('Su jugada', playNames(v.did), () => playList(...field('did')), 'Todo', 'Lo que hizo el rival en la mano'),
    hasVillain(v) && h('button.x', { title: 'Quitar lo del rival', onclick: () => setFilter({ villain: emptyVillain() }) }, icon('close')),
  ];
}
