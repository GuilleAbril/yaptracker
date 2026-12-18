// Ventana de la calculadora de equity. Puede haber varias: sueltas (las abre la ventana
// principal con `open_window`) o la de un reproductor, que le sigue paso a paso (le
// manda cada momento con `follow_equity`; al abrirse lo pide con `equity_now`).

import { h, icon } from './dom.js';
import { equity } from './equity.js';
import { call, on } from './store.js';
import { pinButton, sync } from './window.js';

sync();
document.body.prepend(equity.el);
equity.headButtons(
  pinButton(false),
  h('button.tool', {
    title: 'Otra calculadora en una ventana nueva',
    onclick: () => call('open_window', { kind: 'equity', init: null }),
  }, icon('window')));
on('equity-follow', now => equity.follow(now));
on('ranges-changed', list => equity.ranges(list));
await equity.refresh();
const now = await call('equity_now');
if (now) await equity.follow(now);
