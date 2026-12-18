// Gráfica de ganancias acumuladas, dibujada a mano en un canvas.

import { h, hideTip, showTip } from './dom.js';
import { day, num, signed, tourney } from './format.js';
import { set, setFilter, state } from './store.js';

// El grosor y la etiqueta al final distinguen las líneas sin depender del color.
const LINES = [
  { key: 'showdown', label: 'Con showdown', color: '--line-showdown', width: 1.5 },
  { key: 'rest', label: 'Sin showdown', color: '--line-rest', width: 1.5 },
  { key: 'ev', label: 'EV all-in', color: '--line-ev', width: 1.5 },
  { key: 'net', label: 'Total', color: '--line-net', width: 2.5 },
];
const PAD = { top: 14, right: 118, bottom: 26, left: 64 };

/** Paso redondo (1, 2 o 5 por una potencia de 10) para unas `n` marcas. */
function niceStep(span, n) {
  const raw = span / n;
  const p = 10 ** Math.floor(Math.log10(raw));
  return [1, 2, 5, 10].map(k => k * p).find(s => s >= raw);
}

export class Chart {
  constructor() {
    this.canvas = h('canvas', { role: 'img', 'aria-label': 'Ganancia acumulada por manos jugadas' });
    this.legend = h('div.legend');
    this.plot = h('div.plot', null, this.canvas);
    this.el = h('div.chart', null, this.legend, this.plot);
    this.data = null;
    this.hover = null;
    this.drag = null;
    new ResizeObserver(() => this.draw()).observe(this.plot);
    this.canvas.addEventListener('pointermove', e => this.move(e));
    this.canvas.addEventListener('pointerleave', () => {
      this.hover = null;
      hideTip();
      this.draw();
    });
    this.canvas.addEventListener('pointerdown', e => {
      if (!this.data || e.button) return;
      this.canvas.setPointerCapture(e.pointerId);
      this.drag = [this.at(e), this.at(e)];
    });
    this.canvas.addEventListener('pointerup', () => this.release());
  }

  set(curve) {
    const bb = state.unit === 'bb';
    const net = bb ? curve.bb : curve.net;
    const showdown = bb ? curve.bb_showdown : curve.net_showdown;
    const ev = bb ? curve.bb_ev : curve.ev;
    // En euros viene en céntimos.
    const scale = bb || tourney() ? 1 : 0.01;
    this.data = curve.hands.length < 2 ? null : {
      hands: curve.hands,
      time: curve.time,
      net: net.map(v => v * scale),
      showdown: showdown.map(v => v * scale),
      rest: net.map((v, i) => (v - showdown[i]) * scale),
      ev: ev.map(v => v * scale),
    };
    this.renderLegend();
    this.draw();
  }

  text(v) {
    if (state.unit === 'bb') return signed(v, 0) + ' bb';
    return tourney() ? signed(v) : signed(v, 2) + ' €';
  }

  renderLegend() {
    this.legend.replaceChildren(...[...LINES].reverse().map(l => {
      const off = state.hidden.includes(l.key);
      return h('button', {
        class: off ? 'off' : '', 'aria-pressed': String(!off),
        title: off ? 'Mostrar' : 'Ocultar',
        onclick: () => {
          const hidden = off ? state.hidden.filter(k => k !== l.key) : [...state.hidden, l.key];
          if (hidden.length < LINES.length) set({ hidden }, 'look');
        },
      }, h('i', { style: { background: `var(${l.color})`, height: `${l.width + 0.5}px` } }), l.label);
    }));
  }

  at(e) {
    const { hands } = this.data;
    const { left, width } = this.canvas.getBoundingClientRect();
    const x = (e.clientX - left - PAD.left) / (width - PAD.left - PAD.right);
    const n = Math.max(0, Math.min(1, x)) * hands.at(-1);
    // Los puntos están repartidos por igual, así que el índice sale directo.
    return Math.round((n / hands.at(-1)) * (hands.length - 1));
  }

  move(e) {
    if (!this.data) return;
    const d = this.data;
    const i = this.hover = this.at(e);
    if (this.drag) this.drag[1] = i;
    cancelAnimationFrame(this.frame);
    this.frame = requestAnimationFrame(() => this.draw());
    const row = l => h('div', null, h('i', { style: { background: `var(${l.color})` } }), l.label, h('b', null, this.text(d[l.key][i])));
    const [a, b] = this.drag ? [...this.drag].sort((x, y) => x - y) : [i, i];
    showTip(e.clientX, e.clientY, ...(b > a
      ? [h('strong', null, `${day(d.time[a])} – ${day(d.time[b])}`),
        h('div', null, 'Manos', h('b', null, num(d.hands[b] - d.hands[a]))),
        h('div', null, 'Ganancia', h('b', null, this.text(d.net[b] - d.net[a]))),
        h('small', null, 'Suelta para ver solo estas fechas')]
      : [h('strong', null, day(d.time[i])),
        h('div', null, 'Mano', h('b', null, num(d.hands[i]))),
        ...[...LINES].reverse().filter(l => !state.hidden.includes(l.key)).map(row)]));
  }

  release() {
    const drag = this.drag;
    this.drag = null;
    if (!drag || !this.data) return;
    const [a, b] = [...drag].sort((x, y) => x - y);
    if (b - a < 8) return this.draw();
    hideTip();
    const floor = t => t - (t % 86400);
    setFilter({ preset: 'custom', from: floor(this.data.time[a]), to: floor(this.data.time[b]) + 86399 });
  }

  draw() {
    const { width: W, height: H } = this.plot.getBoundingClientRect();
    if (!W || !H) return;
    const dpr = devicePixelRatio;
    const c = this.canvas;
    if (c.width !== Math.round(W * dpr) || c.height !== Math.round(H * dpr)) {
      c.width = Math.round(W * dpr);
      c.height = Math.round(H * dpr);
      c.style.width = `${W}px`;
      c.style.height = `${H}px`;
    }
    const g = c.getContext('2d');
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, W, H);
    const css = getComputedStyle(document.documentElement);
    const color = name => css.getPropertyValue(name).trim();
    g.font = `12px ${css.getPropertyValue('--font')}`;
    g.textBaseline = 'middle';
    const d = this.data;
    if (!d) {
      g.fillStyle = color('--text-2');
      g.textAlign = 'center';
      g.fillText('No hay manos con estos filtros', W / 2, H / 2);
      return;
    }
    const lines = LINES.filter(l => !state.hidden.includes(l.key));
    let [lo, hi] = [0, 0];
    for (const l of lines) for (const v of d[l.key]) {
      if (v < lo) lo = v;
      if (v > hi) hi = v;
    }
    const step = niceStep(hi - lo || 1, Math.max(3, H / 70));
    [lo, hi] = [Math.floor(lo / step) * step, Math.ceil(hi / step) * step || step];
    const total = d.hands.at(-1);
    const x = n => PAD.left + (n / total) * (W - PAD.left - PAD.right);
    const y = v => PAD.top + ((hi - v) / (hi - lo)) * (H - PAD.top - PAD.bottom);

    g.lineWidth = 1;
    g.textAlign = 'right';
    const digits = step < 1 ? 2 : 0;
    for (let v = lo; v <= hi + step / 2; v += step) {
      const zero = Math.abs(v) < step / 2;
      const py = Math.round(y(v)) + 0.5;
      g.strokeStyle = color(zero ? '--axis' : '--grid');
      g.beginPath();
      g.moveTo(PAD.left, py);
      g.lineTo(W - PAD.right, py);
      g.stroke();
      g.fillStyle = color('--text-2');
      g.fillText(num(zero ? 0 : v, digits), PAD.left - 10, py);
    }
    const xs = niceStep(total, Math.max(2, W / 140));
    g.textAlign = 'center';
    for (let n = xs < 1 ? 1 : xs; n <= total; n += Math.max(1, xs)) g.fillText(num(n), x(n), H - 10);

    if (this.drag) {
      const [a, b] = this.drag.map(i => x(d.hands[i]));
      g.fillStyle = color('--hover');
      g.fillRect(Math.min(a, b), PAD.top, Math.abs(b - a), H - PAD.top - PAD.bottom);
    }
    g.lineJoin = g.lineCap = 'round';
    for (const l of lines) {
      g.strokeStyle = color(l.color);
      g.lineWidth = l.width;
      g.beginPath();
      d.hands.forEach((n, i) => g.lineTo(x(n), y(d[l.key][i])));
      g.stroke();
    }
    const dot = (px, py, name) => {
      g.beginPath();
      g.arc(px, py, 4, 0, 7);
      g.fillStyle = color(name);
      g.strokeStyle = color('--surface');
      g.lineWidth = 2;
      g.stroke();
      g.fill();
    };
    this.endLabels(g, lines.map(l => ({ l, py: y(d[l.key].at(-1)), v: d[l.key].at(-1) })), W, H, color, dot);

    if (this.hover != null) {
      const px = x(d.hands[this.hover]);
      g.strokeStyle = color('--axis');
      g.lineWidth = 1;
      g.beginPath();
      g.moveTo(px, PAD.top);
      g.lineTo(px, H - PAD.bottom);
      g.stroke();
      for (const l of lines) dot(px, y(d[l.key][this.hover]), l.color);
    }
  }

  /** Nombre y valor al final de cada línea; si chocan se separan y se unen con un trazo. */
  endLabels(g, ends, W, H, color, dot) {
    const gap = 32;
    ends.sort((a, b) => a.py - b.py);
    ends.forEach((e, i) => { e.ty = Math.max(e.py, i ? ends[i - 1].ty + gap : PAD.top + 12); });
    for (let i = ends.length - 1, max = H - PAD.bottom - 10; i >= 0; i--) {
      ends[i].ty = Math.min(ends[i].ty, max);
      max = ends[i].ty - gap;
    }
    const left = W - PAD.right;
    g.textAlign = 'left';
    for (const { l, py, ty, v } of ends) {
      g.strokeStyle = color('--axis');
      g.lineWidth = 1;
      g.beginPath();
      g.moveTo(left + 6, py);
      g.lineTo(left + 16, ty);
      g.stroke();
      dot(left, py, l.color);
      g.fillStyle = color('--text');
      g.fillText(this.text(v), left + 20, ty - 7);
      g.fillStyle = color('--text-2');
      g.fillText(l.label, left + 20, ty + 8);
    }
  }
}
