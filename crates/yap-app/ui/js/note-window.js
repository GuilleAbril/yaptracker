// Nota de un jugador en una ventana pequeña, que se abre desde el punto de su panel (en una
// mesa o en un reproductor). Pensada para escribir sin dejar de jugar: se guarda y se cierra
// con Intro o al volver a la mesa, y con Esc se cierra sin cambiar nada.

import { h } from './dom.js';
import { call, saveNote } from './store.js';
import { current, sync } from './window.js';

sync();
const { site, name, text: before } = await call('window_init');
const status = h('small.note-status');
const text = h('textarea', {
  spellcheck: true, value: before, placeholder: `Cómo juega ${name}, lecturas…`, 'aria-label': `Nota sobre ${name}`,
  oninput: () => { status.textContent = ''; },
});
document.body.append(h('div.note-window', null, text,
  h('div.note-foot', null, h('span', null, 'Intro: guardar · Esc: dejarla como estaba · Mayús+Intro: otra línea'), status)));
text.focus();
text.setSelectionRange(before.length, before.length);

let closing = false;
async function finish(save) {
  if (closing) return;
  closing = true;
  try {
    if (save && text.value.trim() !== before.trim()) await saveNote(site, name, text.value);
    await current.destroy();
  } catch (e) {
    // Sin guardar no se cierra: se perdería lo escrito.
    closing = false;
    status.textContent = `No se ha podido guardar: ${e}`;
  }
}

document.addEventListener('keydown', e => {
  if (e.key === 'Escape') finish(false);
  else if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
    e.preventDefault();
    finish(true);
  }
});
// Al volver a la mesa (o a cualquier otro sitio). Un momento después, por si solo ha sido
// el menú del botón derecho.
addEventListener('blur', () => setTimeout(() => document.hasFocus() || finish(true), 150));
current.onCloseRequested(e => {
  e.preventDefault();
  finish(true);
});
