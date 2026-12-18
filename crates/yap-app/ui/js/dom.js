// Lo mínimo para crear elementos. El texto entra siempre como texto, nunca como
// HTML: los nicks los eligen otros.

export function h(tag, props, ...children) {
  const [name, ...classes] = tag.split('.');
  const el = document.createElement(name || 'div');
  if (classes.length) el.className = classes.join(' ');
  for (const [k, v] of Object.entries(props ?? {})) {
    if (v == null || v === false) continue;
    if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else if (k === 'class') el.className += ' ' + v;
    else if (k === 'style') for (const [p, x] of Object.entries(v)) el.style.setProperty(p, x);
    else if (k in el && k !== 'list') el[k] = v;
    else el.setAttribute(k, v === true ? '' : v);
  }
  el.append(...children.flat(3).filter(c => c != null && c !== false));
  return el;
}

const PATHS = {
  chart: 'M3 20h18M4 15l5-5 4 4 7-8',
  hands: 'M8 4h9a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2ZM3 8v9M12.500 9.500 10 13l2.500 3.500L15 13Z',
  players: 'M9 11a3.500 3.500 0 1 0 0-7 3.500 3.500 0 0 0 0 7ZM2.500 20c0-3.500 2.800-6 6.500-6s6.500 2.500 6.500 6M16 4.500a3.500 3.500 0 0 1 0 6.300M18 14.500c2.200.8 3.500 2.800 3.500 5.500',
  import: 'M12 3v12M7.500 10.500 12 15l4.500-4.500M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2',
  theme: 'M12 3a9 9 0 1 0 9 9 7 7 0 0 1-9-9Z',
  close: 'M6 6l12 12M18 6 6 18',
  down: 'M6 9l6 6 6-6',
  first: 'M18 6l-7 6 7 6ZM7 6v12',
  prev: 'M16 6l-8 6 8 6Z',
  play: 'M8 5l11 7-11 7Z',
  pause: 'M9 5v14M15 5v14',
  next: 'M8 6l8 6-8 6Z',
  last: 'M6 6l7 6-7 6ZM17 6v12',
  equity: 'M11 4a8 8 0 1 0 8 8h-8ZM14 2.500a8 8 0 0 1 7.500 7.500H14Z',
  grid: 'M4 4h7v7H4ZM13 4h7v7h-7ZM4 13h7v7H4ZM13 13h7v7h-7Z',
  cards: 'M4 6.500 11 4.500l3 11-7 2ZM13.500 5.500 16 5l4 11.500-6 1.800',
  folder: 'M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z',
  eye: 'M2 12s3.500-7 10-7 10 7 10 7-3.500 7-10 7S2 12 2 12ZM12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6Z',
  eyeoff: 'M2 12s3.500-7 10-7 10 7 10 7-3.500 7-10 7S2 12 2 12ZM12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6ZM4 4l16 16',
  pin: 'M9 3h6l-1 6 4 4H6l4-4ZM12 13v8',
  window: 'M4 5h16v14H4ZM4 9h16',
  hud: 'M4 6h16v12H4ZM7 10h3M7 14h3M13 10h4M13 14h4',
  save: 'M5 4h11l3 3v13H5ZM8 4v5h7V4M8 20v-6h8v6',
};

export function icon(name) {
  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('class', 'icon');
  svg.setAttribute('aria-hidden', 'true');
  const p = document.createElementNS(ns, 'path');
  p.setAttribute('d', PATHS[name]);
  svg.append(p);
  return svg;
}

const tip = document.getElementById('tip');

/** Enseña un cartel junto al puntero. `content` es texto o elementos. */
export function showTip(x, y, ...content) {
  tip.replaceChildren(...content);
  tip.hidden = false;
  const { width, height } = tip.getBoundingClientRect();
  const left = x + 16 + width > innerWidth - 8 ? x - 16 - width : x + 16;
  const top = Math.min(Math.max(8, y - height / 2), innerHeight - height - 8);
  tip.style.transform = `translate(${Math.max(8, left)}px, ${top}px)`;
}

export function hideTip() {
  tip.hidden = true;
}
