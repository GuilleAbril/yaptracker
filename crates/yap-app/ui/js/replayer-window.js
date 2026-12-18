// Reproductor en una ventana aparte, una por mano. Abre la que le dice la ventana
// principal (`window_init`) y recorre la lista de manos de esa ventana, que está en Rust
// (`replayer_step`, que también sabe por qué mano va): así no hace falta preguntarle nada.

import { h } from './dom.js';
import { limit } from './format.js';
import { Replayer } from './replayer.js';
import { call, onNote, state } from './store.js';
import { current, send, sync } from './window.js';

/** Los pasos por la lista, uno detrás de otro aunque se pulse muy seguido. */
let steps = Promise.resolve();

const replayer = new Replayer({
  window: true,
  step: by => {
    steps = steps.then(() => call('replayer_step', { by }))
      .then(hand => { if (hand != null) open(hand); }, e => console.error(e));
  },
  close: () => current.close(),
  player: p => {
    send('main', 'show-player', p);
    return true;
  },
});

async function open(hand) {
  await replayer.open(hand);
  const d = replayer.hand;
  if (d) current.setTitle(`${limit(d.bb, d.sb, d.tourney)} · mano ${d.game_no} · Reproductor`);
}

sync(() => replayer.draw());
onNote(n => replayer.noteChanged(n));
state.boot = await call('boot');
document.body.prepend(h('div.solo', null, replayer.el));
document.addEventListener('keydown', e => {
  if (e.ctrlKey || e.altKey || e.target.matches('input:not([type=range]), select')) return;
  if (e.key === ' ' && e.target.matches('button, summary')) return;
  const done = e.key === 'ArrowUp' ? (replayer.step(-1), true)
    : e.key === 'ArrowDown' ? (replayer.step(1), true)
      : replayer.key(e);
  if (done) e.preventDefault();
});
await open((await call('window_init')).hand);
