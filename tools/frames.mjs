// Con la app abierta con puerto de depuración (ver CLAUDE.md), comprueba en miles de manos
// reales que en el reproductor no aparecen ni desaparecen fichas en ningún paso.
// uso: node tools/frames.mjs
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
const src = readFileSync(new URL('../crates/yap-app/ui/js/replayer.js', import.meta.url), 'utf8');
const body = src.slice(src.indexOf("const STREETS"), src.indexOf('export class Replayer'))
  // Fuera de un módulo no puede haber `export`: se quitan todos.
  .replace(/^export /gm, '');
const check = `${body}
const inv = window.__TAURI__.core.invoke; let bad = [], n = 0, two = 0;
for (const g of ['cash','tourney']) for (const sort of ['time','net']) for (const desc of [true,false]) {
  const s = await inv('select_hands', { filter: { game: g }, sort, desc });
  for (let from = 0; from < Math.min(s.count, 600); from += 200) for (const r of await inv('hands_page', { from, count: 200 })) {
    const h = await inv('replay', { hand: r.hand, upto: false }); n++;
    const total = sum(h.seats.map(s => s.stack));
    const fs = frames(h);
    fs.forEach((f, i) => { const t = sum(f.stacks) + sum(f.bets) + f.pot + (f.end ? h.rake : 0); if (t !== total) bad.push([h.game_no, i, f.text, t - total]); });
    const e = fs.at(-1); h.seats.forEach((s, i) => { if (e.stacks[i] !== s.stack + s.net) bad.push([h.game_no, 'final', s.no, e.stacks[i] - s.stack - s.net]); });
    if (fs.some(f => f.stacks.some(x => x < 0))) bad.push([h.game_no, 'negativo']);
  }
}
({ n, bad: bad.length, ej: bad.slice(0, 6) })`;
const { execFileSync } = await import('node:child_process');
console.log(execFileSync('node', [fileURLToPath(new URL('drive.mjs', import.meta.url)), 'js:' + check], { encoding: 'utf8', maxBuffer: 1e8 }));
