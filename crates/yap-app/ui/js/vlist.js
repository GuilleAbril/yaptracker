// Lista que solo crea las filas que se ven. Con medio millón de manos se desplaza
// igual que con cien.

import { h } from './dom.js';

const PAGE = 200;
const SPARE = 12; // filas de más por arriba y por abajo

export class VList {
  /** `fetch(desde, cuántas)` trae datos; `row(dato, índice)` devuelve las celdas. */
  constructor({ height, fetch, row, open }) {
    Object.assign(this, { height, fetch, row, open });
    this.count = 0;
    this.version = 0;
    this.selected = -1;
    this.pages = new Map();
    this.shown = new Map();
    this.sizer = h('div.vsize');
    this.el = h('div.vlist', { tabIndex: 0, onscroll: () => this.schedule() }, this.sizer);
    const pick = e => {
      const i = e.target.closest('.row')?.dataset.i;
      if (i != null) this.select(Number(i));
    };
    this.sizer.addEventListener('click', pick);
    this.sizer.addEventListener('auxclick', e => e.button === 1 && pick(e));
    new ResizeObserver(() => this.schedule()).observe(this.el);
  }

  reset(count, keepScroll = false) {
    this.version++;
    this.count = count;
    this.selected = -1;
    this.pages.clear();
    this.shown.clear();
    this.sizer.replaceChildren();
    this.sizer.style.height = `${count * this.height}px`;
    if (!keepScroll) this.el.scrollTop = 0;
    this.schedule();
  }

  schedule() {
    this.frame ??= requestAnimationFrame(() => {
      this.frame = null;
      this.render();
    });
  }

  item(i) {
    const p = Math.floor(i / PAGE);
    const page = this.pages.get(p);
    if (page) return page[i - p * PAGE];
    if (page === undefined) this.load(p);
    return undefined;
  }

  async load(p) {
    this.pages.set(p, null); // pedida
    const version = this.version;
    const rows = await this.fetch(p * PAGE, PAGE);
    if (version !== this.version) return;
    this.pages.set(p, rows);
    // Olvidar lo más lejano para no acumular memoria al recorrer la lista entera.
    if (this.pages.size > 40) {
      const far = [...this.pages.keys()].sort((a, b) => Math.abs(b - p) - Math.abs(a - p));
      far.slice(0, 20).forEach(k => this.pages.delete(k));
    }
    this.schedule();
  }

  render() {
    const from = Math.max(0, Math.floor(this.el.scrollTop / this.height) - SPARE);
    const to = Math.min(this.count, Math.ceil((this.el.scrollTop + this.el.clientHeight) / this.height) + SPARE);
    for (const [i, el] of this.shown) {
      if (i < from || i >= to) {
        el.remove();
        this.shown.delete(i);
      }
    }
    for (let i = from; i < to; i++) {
      let el = this.shown.get(i);
      if (!el) {
        el = h('div.row', { class: i % 2 ? 'odd' : '', style: { transform: `translateY(${i * this.height}px)` } });
        el.dataset.i = i;
        this.shown.set(i, el);
        this.sizer.append(el);
      }
      const data = el.filled ? null : this.item(i);
      if (data) {
        el.filled = true;
        el.append(...this.row(data, i));
      }
      el.classList.toggle('selected', i === this.selected);
    }
    // Ir pidiendo lo que viene, en el sentido en que se desplaza.
    const ahead = from >= (this.from ?? 0) ? to + PAGE : from - PAGE;
    this.from = from;
    if (ahead >= 0 && ahead < this.count) this.item(ahead);
  }

  /** Marca la fila `i` y la abre (`open(dato, i)`). */
  async select(i) {
    if (!this.mark(i)) return;
    const p = Math.floor(i / PAGE);
    const data = this.pages.get(p)?.[i - p * PAGE] ?? (await this.fetch(i, 1))[0];
    if (data && this.selected === i) this.open?.(data, i);
  }

  /** Teclado: flechas, Av Pág / Re Pág (y con `ends`, Inicio y Fin) mueven la marca
   * sin abrir nada; Intro abre la marcada, como un clic. Devuelve si era suya. */
  key(e, ends = true) {
    const at = this.selected;
    if (e.key === 'Enter') {
      if (at >= 0) this.select(at);
      return at >= 0;
    }
    const page = Math.max(1, Math.floor(this.el.clientHeight / this.height) - 1);
    const to = {
      ArrowDown: at + 1, ArrowUp: at - 1, PageDown: at + page, PageUp: at - page,
      ...(ends ? { Home: 0, End: this.count - 1 } : {}),
    }[e.key];
    if (to == null || !this.count) return false;
    this.mark(Math.max(0, Math.min(to, this.count - 1)));
    return true;
  }

  /** Marca la fila `i` y la deja a la vista, sin abrirla. */
  mark(i) {
    if (i < 0 || i >= this.count) return false;
    this.selected = i;
    const top = i * this.height;
    const view = this.el.clientHeight;
    if (top < this.el.scrollTop) this.el.scrollTop = top;
    else if (top + this.height > this.el.scrollTop + view) this.el.scrollTop = top + this.height - view;
    this.schedule();
    return true;
  }
}

/** Cabecera con columnas que ordenan. `columns`: [clave, texto, ayuda]. */
export function header(columns, sort, desc, pick) {
  return h('div.head', null, columns.map(([key, label, title]) => key
    ? h('button', {
      class: sort === key ? (desc ? 'desc' : 'asc') : '', title,
      onclick: () => pick(key, sort === key ? !desc : key !== 'name'),
    }, label)
    : h('span', { title }, label)));
}
