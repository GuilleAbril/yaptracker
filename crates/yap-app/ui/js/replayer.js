// Reproductor: convierte una mano en una lista de fotogramas y los va enseñando.
//
// El HUD: en su propia ventana lo pinta `yap_hud` encima (como en las mesas), para que
// los paneles puedan salirse de la ventana sin cortarse; la página solo le dice dónde
// está la mesa y cada asiento (`hud_layer`). Dentro de la ventana principal lo pinta la
// página. En los dos casos los paneles empiezan donde diga el HUD en uso
// (`Replay::places`) y lo que se arrastra dura mientras el reproductor siga abierto.

import { h, icon } from './dom.js';
import { card, fast, limit, num, sign, when } from './format.js';
import { call, go, remember, savedRange, state } from './store.js';
import { pinButton } from './window.js';

const STREETS = ['Preflop', 'Flop', 'Turn', 'River'];
const CARDS_AT = [0, 3, 4, 5]; // cartas en la mesa en cada calle
const POSTS = ['sb', 'bb', 'dead', 'ante'];
const VERB = { fold: 'Se retira', check: 'Pasa', call: 'Iguala', bet: 'Apuesta', raise: 'Sube a' };
const MINUS = '−';

const sum = list => list.reduce((a, b) => a + b, 0);

const HUD_MODES = [
  ['table', 'En la mesa', 'Con las manos jugadas hasta esta: lo que se habría visto en la mesa'],
  ['all', 'Todo', 'Con todas las manos de la base de datos'],
  ['off', 'No', 'Sin HUD'],
];

/** Un número del HUD con su color: el de la celda o el de su tono. Fuera de lo esperado
 * lleva una marca (azul por debajo, roja por encima). */
function hudValue(c) {
  const out = c.color && c.out && !c.weak ? (c.out < 0 ? ' lo' : ' hi') : '';
  return h('b', {
    class: `t${c.tone}${c.weak ? ' weak' : ''}${out}${c.kind === 'name' ? ' nick' : ''}`,
    style: c.color ? { color: c.color } : null,
    title: cellTitle(c),
  }, c.text);
}

/** Un bloque de HUD: líneas de números con su color, o una rejilla en los grandes. Igual
 * que en las mesas. */
export function hudBox(hud, onclick, onnote) {
  if (hud.grid) {
    const cols = Math.max(1, ...hud.lines.map(l => l.length));
    // Como `yap_core::hud::grid_columns`: el nick se queda con las columnas que sobran
    // en su fila y lo de detrás se corre a la derecha.
    return h('button.hudbox.cols', { onclick, title: 'Ver todas las estadísticas', style: { '--cols': cols, '--rows': hud.lines.length, '--hud-size': hud.size ?? 1 } },
      noteDot(hud, onnote),
      hud.lines.flatMap((line, r) => {
        const extra = cols - line.length;
        const name = line.findIndex(c => c.kind === 'name');
        return line.map((c, j) => {
          const el = hudValue(c);
          el.style.gridRow = r + 1;
          const at = name >= 0 && j > name ? j + extra : j;
          el.style.gridColumn = j === name ? `${at + 1} / span ${1 + extra}` : at + 1;
          return el;
        });
      }));
  }
  const cell = c => [c.before && h('i', null, c.before), hudValue(c)];
  return h('button.hudbox', { onclick, title: 'Ver todas las estadísticas', style: { '--hud-size': hud.size ?? 1 } },
    noteDot(hud, onnote),
    hud.lines.map(line => h('div', null, line.map(cell))));
}

/** Con nota: un punto ámbar en la esquina, con la nota al pasar el ratón (como en las
 * mesas). Con `onnote`, un clic en él la escribe, y sin nota sale al pasar por el panel. */
const noteDot = (hud, onnote) => (hud.note || onnote) && h('i.hud-note', {
  class: [!hud.note && 'empty', onnote && 'can'].filter(Boolean).join(' '),
  title: [hud.note && `Nota:\n${hud.note}`, onnote && `Clic para ${hud.note ? 'cambiar la' : 'escribir una'} nota`].filter(Boolean).join('\n\n'),
  // Que pulsarlo no arrastre el panel ni abra sus estadísticas.
  onpointerdown: onnote && (e => e.stopPropagation()),
  onclick: onnote && (e => {
    e.stopPropagation();
    onnote(e);
  }),
});

/** Lo que sale al pasar el ratón por un número: nombre, qué es y con cuántas ocasiones
 * (lo mismo que en las mesas, `yap_hud::tip_lines`). */
export function cellTitle(c) {
  const expected = c.expected ? ` · se espera de ${num(c.expected[0])} a ${num(c.expected[1])} %` : '';
  if (c.kind === 'name') return c.text;
  const count = c.kind === 'hands' ? `${num(c.count)} manos`
    : c.kind === 'bb100' ? `En ${num(c.count)} manos`
      : c.kind === 'af' ? `${num(c.done)} apuestas y subidas, ${num(c.count)} igualadas${expected}`
        : `${num(c.done)} de ${num(c.count)} veces${expected}`;
  return [c.short, c.name, count].filter(Boolean).join('\n');
}

/** El desplegable con todo, por apartados. */
function hudPopup(name, hud) {
  const item = c => h('div', null, h('span', { title: c.short }, c.short),
    hudValue(c),
    h('small', null, c.expected ? `${num(c.expected[0])}-${num(c.expected[1])}` : ''),
    h('small', null, c.kind === 'af' || c.kind === 'name' ? '' : num(c.count)));
  return h('div.hudpop', { onclick: e => e.stopPropagation() },
    h('div.hudpop-name', null, name),
    hud.note && h('p.hudpop-note', null, hud.note),
    h('div.hudpop-grid', null, hud.sections.map(([title, items]) =>
      h('section', null, h('h4', null, title), items.map(item)))));
}

/** Estado de la mesa tras cada acción. Los importes son lo que se añade al bote. */
export function frames(hand) {
  const seats = hand.seats;
  const zero = seats.map(() => 0);
  const all = [];
  let now = {
    street: 0,
    pot: hand.bonus, // lo que pone la sala, lo de calles anteriores y el dinero muerto
    bets: zero,
    stacks: seats.map(s => s.stack),
    folded: seats.map(s => !s.active),
  };
  let back = zero; // lo ya devuelto a cada uno
  // `event` dice qué ha pasado en este fotograma: solo vale para él.
  const push = (patch, event) => {
    now = { ...now, ...patch };
    all.push({ ...now, ...event });
  };
  const deal = street => {
    // Lo que nadie ha igualado de la apuesta más alta vuelve a su dueño.
    const [top, second] = [...now.bets].sort((a, b) => b - a);
    const extra = now.bets.map(x => (x === top ? top - second : 0));
    back = back.map((x, i) => x + extra[i]);
    push({
      street,
      pot: now.pot + sum(now.bets) - sum(extra),
      bets: zero,
      stacks: now.stacks.map((x, i) => x + extra[i]),
    }, { deal: true, text: STREETS[street] });
  };

  let started = false;
  for (const a of hand.actions) {
    // Las ciegas van todas en el primer fotograma.
    if (!started && !POSTS.includes(a.act)) {
      started = true;
      push({}, { deal: true, text: STREETS[0] });
    }
    while (now.street < a.street) deal(now.street + 1);
    const at = (list, f) => list.map((x, i) => (i === a.seat ? f(x) : x));
    const next = {
      pot: now.pot + a.dead,
      bets: at(now.bets, x => x + a.amount - a.dead),
      stacks: at(now.stacks, x => x - a.amount),
      folded: a.act === 'fold' ? at(now.folded, () => true) : now.folded,
    };
    if (started) push(next, { action: a });
    else now = { ...now, ...next };
  }
  if (!started) push({}, { deal: true, text: STREETS[0] });
  // Si van all-in, el resto de la mesa sale sin más acciones.
  const known = hand.board.filter(c => c < 52).length;
  while (now.street < 3 && CARDS_AT[now.street + 1] <= known) deal(now.street + 1);
  push(
    { pot: 0, bets: zero, stacks: now.stacks.map((x, i) => x + seats[i].won + seats[i].returned - back[i]) },
    { end: true, text: hand.showdown ? 'Showdown' : 'Final' },
  );
  return all;
}

export class Replayer {
  /** `step(±1)`: mano anterior o siguiente de la lista. `player(jugador)`: ver sus
   * estadísticas. `window`: está en una ventana aparte. */
  constructor({ step, close, player = p => go('summary', { player: p }), window = false }) {
    this.step = step;
    this.player = player;
    this.inWindow = window;
    this.close = () => {
      this.stop();
      close();
    };
    this.el = h('div.card.replayer');
    this.asked = 0;
    /** El HUD lo pinta `yap_hud` encima de la ventana (ver arriba). */
    this.native = window;
    /** Lo arrastrado en la página, por «asientos:sitio»; y cuántas veces se ha pedido
     * devolverlo todo a su sitio (para `yap_hud`). */
    this.hudAt = {};
    this.resets = 0;
  }

  async open(hand) {
    const id = ++this.asked;
    this.stop();
    this.handId = hand;
    try {
      const upto = state.hud !== 'all';
      // El HUD, con las manos de las fechas del filtro.
      const d = await call('replay', { hand, upto, ...savedRange() });
      if (id !== this.asked) return;
      const same = this.hand?.game_no === d.game_no;
      this.hand = d;
      this.upto = upto;
      this.popup = null;
      if (same) return this.drawFrame(); // solo ha cambiado el HUD
      this.frames = frames(d);
      this.at = 0;
      this.build();
    } catch (e) {
      this.hand = null;
      this.el.replaceChildren(h('p.error', null, String(e)));
    }
  }

  /** Ha cambiado la nota de alguien: si está en la mano, se rehace su HUD. */
  noteChanged({ site, name }) {
    if (this.hand?.site === site && this.hand.seats.some(s => s.name === name)) this.open(this.handId);
  }

  money(v) {
    const d = this.hand;
    if (state.unit === 'bb') return num(v / d.bb, v % d.bb ? 1 : 0) + ' bb';
    return d.tourney ? num(v) : num(v / 100, 2) + ' €';
  }

  describe(f) {
    const a = f.action;
    if (a.act === 'fold' || a.act === 'check') return VERB[a.act];
    const v = a.act === 'raise' ? f.bets[a.seat] : a.amount;
    return `${VERB[a.act]} ${this.money(v)}${a.all_in ? ' (all-in)' : ''}`;
  }

  build() {
    const d = this.hand;
    const last = this.frames.length - 1;
    const site = state.boot.sites.find(s => s[0] === d.site)?.[1];
    const tool = (name, title, onclick) => h('button.tool', { title, 'aria-label': title, onclick }, icon(name));
    this.table = h('div.table', { onclick: () => this.popup != null && this.togglePopup(this.popup) });
    // Si cambia el tamaño de la mesa, el HUD de encima tiene que saberlo.
    this.resize?.disconnect();
    this.resize = new ResizeObserver(() => (this.native ? this.layer() : this.fitHud()));
    this.resize.observe(this.table);
    this.playButton = tool('play', 'Reproducir (espacio)', () => this.play());
    this.slider = h('input', {
      type: 'range', min: 0, max: last, 'aria-label': 'Momento de la mano',
      oninput: e => this.show(Number(e.target.value)),
    });
    this.log = h('div.log');
    // El de Winamax son tres números que aquí se guardan mezclados: se enseña el suyo.
    const no = d.raw.match(/ - HandId: #([\d-]+) - /)?.[1].replace(/-\d+$/, '') ?? d.game_no;
    const copy = h('button', {
      onclick: async () => {
        await navigator.clipboard.writeText(d.raw);
        copy.textContent = 'Copiado';
        setTimeout(() => { copy.textContent = 'Copiar'; }, 1500);
      },
    }, 'Copiar');
    this.el.replaceChildren(
      h('div.title', null,
        h('div', null,
          h('b', null, `${limit(d.bb, d.sb, d.tourney)}${d.snap ? ` ${fast(d.site)}` : ''} · ${site}`),
          h('small', null, `${when(d.time)} · mano ${no}${d.table ? ` · ${d.table}` : ''}`)),
        tool('prev', 'Mano anterior de la lista (↑)', () => this.step(-1)),
        tool('next', 'Mano siguiente de la lista (↓)', () => this.step(1)),
        this.inWindow && pinButton(false),
        tool('close', this.inWindow ? 'Cerrar la ventana (Esc)' : 'Cerrar (Esc)', this.close)),
      this.table,
      h('div.controls', null,
        tool('first', 'Al principio (Inicio)', () => this.show(0)),
        tool('prev', 'Atrás (←)', () => this.show(this.at - 1)),
        this.playButton,
        tool('next', 'Adelante (→)', () => this.show(this.at + 1)),
        tool('last', 'Al final (Fin)', () => this.show(last)),
        this.slider,
        tool('equity', 'Calculadora de equity en otra ventana: sigue a la mano', () => call('open_equity', { now: this.equityNow() })),
        this.revealButton = h('button.tool', {
          onclick: () => {
            remember({ reveal: state.reveal === 'end' ? 'always' : 'end' });
            this.drawFrame();
          },
        }),
        h('span.hudlabel', null, 'HUD'),
        this.resetHud = h('button.tool.hudreset', {
          hidden: !this.native && !Object.keys(this.hudAt).length,
          title: 'Devolver los HUD a su sitio (el que diga el HUD en uso, en «Editar HUD»)',
          onclick: () => {
            this.hudAt = {};
            this.resets++;
            this.resetHud.hidden = !this.native;
            this.drawFrame();
          },
        }, '↺'),
        h('div.segment', null, HUD_MODES.map(([mode, label, title]) => h('button', {
          class: state.hud === mode ? 'on' : '', title,
          onclick: e => {
            if (state.hud === mode) return;
            remember({ hud: mode });
            e.currentTarget.parentNode.querySelectorAll('button').forEach((b, i) => b.classList.toggle('on', HUD_MODES[i][0] === mode));
            // Apagar o encender no cambia los números; pasar de «en la mesa» a «todo», sí.
            if (mode === 'off' || (mode !== 'all') === this.upto) this.drawFrame();
            else this.open(this.handId);
          },
        }, label)))),
      h('div.below', null, this.log, h('details.raw', null, h('summary', null, 'Texto original'), copy, h('pre', null, d.raw))),
    );
    this.draw();
  }

  buildLog() {
    const groups = [];
    this.frames.forEach((f, i) => {
      if (f.deal || f.end) groups.push({ f, at: i, actions: [] });
      else groups.at(-1).actions.push([f, i]);
    });
    const name = i => h('span', null, this.hand.seats[i].name);
    const step = (i, cls, ...content) => {
      const el = h('button', { class: cls, onclick: () => this.show(i) }, ...content);
      el.dataset.i = i;
      return el;
    };
    this.log.replaceChildren(...groups.map(({ f, at, actions }) => h('section', null,
      step(at, 'street', f.text, f.street > 0 && !f.end && h('small', null, this.money(f.pot))),
      actions.map(([g, i]) => step(i, g.action.act, name(g.action.seat), h('b', null, this.describe(g)))),
      f.end && this.hand.seats.map((s, i) => s.won > 0 && h('div', null, name(i), h('b', null, `Gana ${this.money(s.won)}`))))));
  }

  show(i) {
    this.at = Math.max(0, Math.min(this.frames.length - 1, i));
    this.drawFrame();
  }

  play() {
    if (this.timer) return this.stop();
    const last = this.frames.length - 1;
    if (this.at === last) this.show(0);
    this.timer = setInterval(() => {
      this.show(this.at + 1);
      if (this.at === last) this.stop();
    }, 850);
    this.playButton.replaceChildren(icon('pause'));
  }

  stop() {
    clearInterval(this.timer);
    this.timer = null;
    this.playButton?.replaceChildren(icon('play'));
  }

  key(e) {
    if (!this.hand) return false;
    const run = {
      ArrowLeft: () => this.show(this.at - 1),
      ArrowRight: () => this.show(this.at + 1),
      Home: () => this.show(0),
      End: () => this.show(this.frames.length - 1),
      ' ': () => this.play(),
      Escape: this.close,
    }[e.key];
    if (e.key === 'Escape' && this.popup != null) {
      this.popup = null;
      this.drawFrame();
      return true;
    }
    run?.();
    return !!run;
  }

  /** Todo, también el registro: hace falta si cambia la unidad. */
  draw() {
    if (!this.hand) return;
    this.buildLog();
    this.drawFrame();
  }

  drawFrame() {
    // La calculadora flotante, si está abierta, va al mismo paso que el reproductor.
    call('follow_equity', { now: this.equityNow() });
    const always = state.reveal === 'always';
    this.revealButton.replaceChildren(icon(always ? 'eye' : 'eyeoff'));
    this.revealButton.classList.toggle('on', always);
    this.revealButton.title = always
      ? 'Se ven las cartas de los rivales desde el principio (también en la calculadora). Clic para verlas solo al final'
      : 'Las cartas de los rivales se ven al final, como en la mesa (y la calculadora no las sabe). Clic para verlas siempre';
    const d = this.hand;
    const f = this.frames[this.at];
    this.slider.value = this.at;
    this.log.querySelector('.now')?.classList.remove('now');
    const step = this.log.querySelector(`[data-i="${this.at}"]`);
    step?.classList.add('now');
    // Solo se mueve el registro: `scrollIntoView` se llevaría también la mesa si no cabe todo.
    const below = this.log.parentElement;
    if (step && below) {
      const [s, b] = [step.getBoundingClientRect(), below.getBoundingClientRect()];
      below.scrollTop += Math.min(0, s.top - b.top) || Math.max(0, s.bottom - b.bottom);
    }

    const parts = [h('div.felt'), h('div.center', null,
      h('div.board', null, d.board.slice(0, CARDS_AT[f.street]).filter(c => c < 52).map(c => card(c, 'big'))),
      h('div.pot', null, f.end ? (d.tourney ? '' : `Comisión ${this.money(d.rake)}`) : ['Bote ', h('b', null, this.money(f.pot + sum(f.bets)))]),
      d.runouts > 1 && f.street > 0 && h('small', null, 'Se repartió dos veces; se ve el primer reparto'))];

    // El usuario abajo; los demás, en su sitio de la mesa (contando los asientos vacíos,
    // como en la sala y en el HUD de mesa).
    const n = d.seats.length;
    const order = d.seats.map((s, i) => [s.no, i]).sort((a, b) => a[0] - b[0]).map(x => x[1]);
    const hero = Math.max(0, order.indexOf(d.hero ?? order[0]));
    order.forEach((i, k) => {
      const known = d.seats[i].slot != null && d.ring;
      const slot = known ? d.seats[i].slot : (k - hero + n) % n;
      const ring = known ? d.ring : n;
      const angle = Math.PI / 2 + (slot / ring) * 2 * Math.PI;
      const place = (rx, ry, turn = 0) => ({
        left: `${50 + Math.cos(angle + turn) * rx}%`,
        top: `${50 + Math.sin(angle + turn) * ry}%`,
      });
      // El HUD, hacia el centro (encima de los de abajo). En rejilla, que es alta, los de
      // los lados van hacia fuera, para no pisarse con el otro del mismo lado (como en
      // las mesas). En la página, que es baja, también los demás que no tengan sitio elegido.
      const outside = d.seats[i].hud?.grid || (!this.native && !d.places?.[`${ring}:${slot}`]);
      const side = outside && Math.abs(Math.cos(angle)) > 0.6;
      const up = side ? Math.sin(angle) < 0 : Math.sin(angle) > 0.2;
      parts.push(this.seat(i, f, place(40, 37), up, slot, ring));
      // Con HUD, las fichas van algo más dentro para no taparlo.
      const hud = state.hud !== 'off' && d.seats.some(s => s.hud);
      // Arriba y abajo, con un HUD en rejilla de la página delante, a los lados de la placa.
      const beside = hud && !this.native && d.seats[i].hud?.grid && Math.abs(Math.cos(angle)) < 0.3;
      const by = left => ({ left, top: Math.sin(angle) < 0 ? '20%' : '80%' });
      if (f.bets[i] > 0) parts.push(h('div.chips', { style: beside ? by('36%') : hud ? place(21, 14) : place(24, 18) }, this.money(f.bets[i])));
      if (d.seats[i].no === d.button) parts.push(h('div.dealer', { style: beside ? by('63%') : place(28, 22, 0.32), title: 'Botón' }, 'D'));
    });
    if (!this.native && this.popup != null && d.seats[this.popup]?.hud && state.hud !== 'off') {
      parts.push(hudPopup(d.seats[this.popup].name, d.seats[this.popup].hud));
    }
    this.table.replaceChildren(...parts);
    this.fitHud();
    this.layer();
  }

  /** Corre los HUD de la página lo justo para que ninguno se salga de la mesa: lo
   * cortaría. (En su ventana los pinta `yap_hud`, que sí puede salirse.) El que taparía
   * a su propio jugador va al sitio de serie: el elegido es para las mesas, que son más
   * altas y donde sí cabe por fuera. Los que se mueven aquí se quedan donde se dejan. */
  fitHud() {
    if (this.native || !this.table?.isConnected) return;
    const px = (b, name) => parseFloat(b.style.getPropertyValue(name)) || 0;
    const t = this.table.getBoundingClientRect();
    const inside = (lo, hi, from, to) => (lo < from ? from - lo : Math.min(0, to - hi));
    const fit = r => [inside(r.left, r.right, t.left + 2, t.right - 2), inside(r.top, r.bottom, t.top + 2, t.bottom - 2)];
    // Primero se mide todo y luego se mueve: así la página se coloca una sola vez.
    [...this.table.querySelectorAll('.hudbox')].map(b => {
      const r = b.getBoundingClientRect();
      const moved = (x, y) => ({ left: r.left + x, right: r.right + x, top: r.top + y, bottom: r.bottom + y });
      const [x0, y0] = [-px(b, '--fx'), -px(b, '--fy')];
      const [fx, fy] = fit(moved(x0, y0));
      const at = moved(x0 + fx, y0 + fy);
      const covers = e => {
        const o = e.getBoundingClientRect();
        return Math.min(o.right, at.right) - Math.max(o.left, at.left) > 4 && Math.min(o.bottom, at.bottom) - Math.max(o.top, at.top) > 4;
      };
      if (b.mine || ![...b.closest('.seat').querySelectorAll('.plate, .hole')].some(covers)) return [b, fx, fy];
      const [dx, dy] = [-px(b, '--dx') / 100 * t.width, -px(b, '--dy') / 100 * t.height];
      const [gx, gy] = fit(moved(x0 + dx, y0 + dy));
      return [b, dx + gx, dy + gy];
    }).forEach(([b, fx, fy]) => {
      b.style.setProperty('--fx', `${fx}px`);
      b.style.setProperty('--fy', `${fy}px`);
    });
  }

  /** Le dice a `yap_hud` dónde está la mesa y dónde va el panel de cada asiento, en
   * píxeles de la ventana (en su propia ventana; si no, nada). */
  layer() {
    if (!this.native) return;
    cancelAnimationFrame(this.layerFrame);
    // Después de que la página se coloque.
    this.layerFrame = requestAnimationFrame(() => {
      const d = this.hand;
      if (!d || !this.table?.isConnected || state.hud === 'off') return call('hud_layer', { layer: null });
      const r = this.table.getBoundingClientRect();
      const k = devicePixelRatio;
      const seats = [...this.table.querySelectorAll('.seat[data-slot]')]
        .filter(el => d.seats[Number(el.dataset.seat)].hud)
        .map(el => {
          const b = el.getBoundingClientRect();
          // Como en la página: abajo, encima del asiento; arriba, debajo; a 3 px.
          const above = el.classList.contains('south');
          return {
            seat: Number(el.dataset.seat), slot: Number(el.dataset.slot), above,
            x: (b.left + b.width / 2 - r.left) * k,
            y: ((above ? b.top - 3 : b.bottom + 3) - r.top) * k,
          };
        });
      const area = [r.left, r.top, r.width, r.height].map(v => Math.round(v * k));
      // Como en la página, algo menores si la mesa es pequeña.
      const scale = Math.min(1, Math.max(0.7, r.width / 900));
      call('hud_layer', { layer: { area, ring: d.ring, reset: this.resets, scale, seats } });
    });
  }

  /** Mover un HUD con el ratón, sin salirse de la mesa, mientras el reproductor siga
   * abierto. En % de la mesa: así sigue en su sitio aunque cambie de tamaño. */
  draggable(box, key) {
    const at = (x, y) => {
      box.style.setProperty('--dx', x);
      box.style.setProperty('--dy', y);
    };
    // Movido aquí: se respeta donde lo dejó, aunque tape algo (`fitHud`).
    box.mine = key in this.hudAt;
    let [x, y] = this.hudAt[key] ?? this.hand.places?.[key] ?? [0, 0];
    at(x, y);
    box.addEventListener('pointerdown', e => {
      if (e.button !== 0) return;
      this.dragged = false;
      const t = this.table.getBoundingClientRect();
      const b = box.getBoundingClientRect();
      // Desde donde se ve: si se había corrido para no salirse, desde ahí.
      const shift = (name, size) => ((parseFloat(box.style.getPropertyValue(name)) || 0) / size) * 100;
      const [x0, y0, sx, sy] = [x + shift('--fx', t.width), y + shift('--fy', t.height), e.clientX, e.clientY];
      const fit = (v, lo, hi) => Math.max(Math.min(lo, 0), Math.min(Math.max(hi, 0), v));
      let moved = false;
      e.preventDefault(); // que no seleccione texto mientras se arrastra
      const move = m => {
        let dx = m.clientX - sx, dy = m.clientY - sy;
        if (!moved && Math.hypot(dx, dy) < 4) return; // un clic con pulso no es arrastrar
        if (!moved) {
          box.style.setProperty('--fx', '0px');
          box.style.setProperty('--fy', '0px');
        }
        moved = true;
        box.classList.add('dragging');
        // Aquí no puede salirse de la mesa: lo cortaría la página.
        dx = fit(dx, t.left - b.left, t.right - b.right);
        dy = fit(dy, t.top - b.top, t.bottom - b.bottom);
        x = Math.round((x0 + (dx / t.width) * 100) * 10) / 10;
        y = Math.round((y0 + (dy / t.height) * 100) * 10) / 10;
        at(x, y);
      };
      // En toda la ventana: el puntero puede salirse del HUD si se mueve rápido.
      const up = () => {
        removeEventListener('pointermove', move);
        removeEventListener('pointerup', up);
        removeEventListener('pointercancel', up);
        box.classList.remove('dragging');
        if (!moved) return;
        this.dragged = true;
        this.hudAt[key] = [x, y];
        box.mine = true;
        this.resetHud.hidden = false;
      };
      addEventListener('pointermove', move);
      addEventListener('pointerup', up);
      addEventListener('pointercancel', up);
    });
  }

  /** Este momento de la mano para la calculadora: los que siguen en ella (el usuario,
   * el primero) con sus cartas si se conocen, la mesa que ha salido y, como muertas, las
   * cartas conocidas de los que ya no juegan. */
  equityNow() {
    const d = this.hand;
    const f = this.frames[this.at];
    const known = i => i === d.hero || f.end || state.reveal === 'always';
    const text = cs => (cs.every(c => c < 52) ? cs.map(c => '23456789TJQKA'[c >> 2] + 'cdhs'[c & 3]).join('') : '');
    const seats = d.seats.map((s, i) => i).filter(i => d.seats[i].active);
    const live = seats.filter(i => !f.folded[i]).sort((a, b) => (b === d.hero) - (a === d.hero));
    return {
      key: `${d.site}:${d.game_no}`,
      title: `${limit(d.bb, d.sb, d.tourney)} · mano ${d.game_no} · ${f.end ? 'final' : STREETS[f.street].toLowerCase()}`,
      players: live.slice(0, 6).map(i => ({ seat: i, name: d.seats[i].name, cards: known(i) ? text(d.seats[i].cards) : '' })),
      board: d.board.slice(0, CARDS_AT[f.street]).filter(c => c < 52).map(c => text([c])).join(' '),
      dead: seats.filter(i => f.folded[i] && known(i)).map(i => text(d.seats[i].cards)).filter(Boolean).join(' '),
    };
  }

  togglePopup(i) {
    this.popup = this.popup === i ? null : i;
    this.drawFrame();
  }

  /** `below`: el asiento está en la mitad de abajo y el HUD va encima, hacia el centro
   * (clase `south`: `below` ya es la zona del historial, que recorta lo que se sale).
   * `slot` y `ring`: el sitio en una mesa de tantos asientos, para saber dónde va su HUD. */
  seat(i, f, style, below, slot, ring) {
    const d = this.hand;
    const s = d.seats[i];
    const folded = f.folded[i];
    const acted = f.action?.seat === i;
    const visible = s.cards[0] < 52 && (i === d.hero || f.end || state.reveal === 'always');
    const rival = s.id != null && i !== d.hero;
    let status;
    if (!s.active) status = 'Ausente';
    else if (f.end && s.net) status = h('span', { class: sign(s.net) }, (s.net > 0 ? '+' : MINUS) + this.money(Math.abs(s.net)));
    else if (acted) status = this.describe(f);
    else if (f.stacks[i] === 0 && !folded) status = 'All-in';
    else status = this.money(f.stacks[i]);
    const hud = !this.native && s.hud && state.hud !== 'off' && hudBox(s.hud, e => {
      e.stopPropagation();
      if (this.dragged) this.dragged = false; // soltar tras arrastrar no abre nada
      else this.togglePopup(i);
    }, i !== d.hero && (e => call('note_open', {
      site: d.site, name: s.name, x: e.clientX * devicePixelRatio, y: e.clientY * devicePixelRatio,
    })));
    if (hud) this.draggable(hud, `${ring}:${slot}`);
    return h('div.seat', {
      class: [folded && 'folded', acted && 'acted', f.end && s.won > 0 && 'winner', below && 'south'].filter(Boolean).join(' '), style,
      'data-seat': i, 'data-slot': slot,
    },
    hud,
    h('div.hole', null, s.active && (visible || !folded) && (visible ? s.cards : [255, 255]).map(c => card(c, 'mid'))),
    h('div.plate', null,
      h('div.name', null, s.position != null && h('small', null, state.boot.positions[s.position]),
        h('button', {
          disabled: !rival, title: rival ? `Ver las estadísticas de ${s.name}` : s.name,
          onclick: () => this.player({ id: s.id, name: s.name, site: d.site }),
        }, s.name)),
      h('div.stack', null, status)));
  }
}
