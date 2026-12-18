// Lo común a las ventanas aparte (reproductores y calculadoras): el tema y las
// preferencias compartidas llegan de las otras ventanas por `localStorage`, y un botón
// para tenerlas siempre encima o no.

import { h, icon } from './dom.js';
import { adopt, state } from './store.js';

export const current = window.__TAURI__.window.getCurrentWindow();
const { emitTo } = window.__TAURI__.event;
export const send = (to, event, payload) => emitTo(to, event, payload);

const dark = matchMedia('(prefers-color-scheme: dark)');
export function look() {
  document.documentElement.dataset.theme = state.theme ?? (dark.matches ? 'dark' : 'light');
}

/** Tema y preferencias. `changed` se llama si otra ventana cambia alguna. */
export function sync(changed) {
  look();
  dark.addEventListener('change', look);
  addEventListener('storage', e => {
    if (e.key !== 'yap' || !adopt(e.newValue)) return;
    look();
    changed?.();
  });
}

/** Botón para que la ventana esté siempre encima de las demás (o no). */
export function pinButton(on) {
  const b = h('button.tool', {
    onclick: async () => {
      on = !on;
      await current.setAlwaysOnTop(on);
      paint();
    },
  }, icon('pin'));
  const paint = () => {
    b.classList.toggle('on', on);
    b.title = on ? 'Siempre encima: clic para que se pueda tapar' : 'Clic para tenerla siempre encima';
  };
  paint();
  return b;
}
