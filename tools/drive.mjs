// Conduce la ventana real por el puerto de depuración de WebView2.
// uso: node drive.mjs paso [paso…]   js:<expr> | shot:<archivo.png> | wait:<ms> | size:WxH |
//      mouse:<mouseMoved|mousePressed|mouseReleased>,x,y
// PAGE=equity (una calculadora) o PAGE=replayer (un reproductor en su ventana); si no, la
// ventana principal. Con varias ventanas del mismo tipo, N=1, N=2… elige cuál.
import { writeFileSync } from 'node:fs';
const PORT = process.env.PORT ?? 9333;
const want = process.env.PAGE;
const mine = t => t.type === 'page'
  && (want ? t.url.includes(`${want}.html`) : !/(equity|replayer)\.html/.test(t.url));
let page;
for (let i = 0; i < 50 && !page; i++) {
  try {
    page = (await (await fetch(`http://127.0.0.1:${PORT}/json`)).json()).filter(mine)[Number(process.env.N ?? 0)];
  } catch { }
  if (!page) await new Promise(r => setTimeout(r, 200));
}
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise(r => { ws.onopen = r; });
let id = 0; const wait = new Map();
ws.onmessage = m => {
  const d = JSON.parse(m.data);
  if (d.id) wait.get(d.id)?.(d);
  else if (d.method === 'Runtime.exceptionThrown') console.log('EXCEPCIÓN', d.params.exceptionDetails.exception?.description ?? d.params.exceptionDetails.text);
  else if (d.method === 'Log.entryAdded') console.log('LOG', d.params.entry.level, d.params.entry.text, d.params.entry.url ?? '');
  else if (d.method === 'Runtime.consoleAPICalled') console.log('CONSOLA', d.params.args.map(a => a.value ?? a.description).join(' '));
};
const send = (method, params = {}) => new Promise(r => { wait.set(++id, r); ws.send(JSON.stringify({ id, method, params })); });
await send('Runtime.enable'); await send('Log.enable');
let down = false;
for (const step of process.argv.slice(2)) {
  const k = step.indexOf(':'); const [op, arg] = [step.slice(0, k), step.slice(k + 1)];
  if (op === 'wait') await new Promise(r => setTimeout(r, Number(arg)));
  if (op === 'size') { const [width, height] = arg.split('x').map(Number); await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false }); }
  if (op === 'shot') { const r = await send('Page.captureScreenshot', { format: 'png' }); writeFileSync(arg, Buffer.from(r.result.data, 'base64')); console.log('foto', arg); }
  if (op === 'js') {
    const r = await send('Runtime.evaluate', { expression: arg, awaitPromise: true, returnByValue: true, replMode: true });
    if (r.result.exceptionDetails) console.log('ERROR', r.result.exceptionDetails.exception?.description);
    else if (r.result.result.value !== undefined) console.log(typeof r.result.result.value === 'object' ? JSON.stringify(r.result.result.value) : r.result.result.value);
  }
  if (op === 'mouse') {
    // Al moverse, el botón sigue como lo dejó el último press/release (para arrastrar).
    const [type, x, y] = arg.split(',');
    if (type !== 'mouseMoved') down = type === 'mousePressed';
    await send('Input.dispatchMouseEvent', { type, x: +x, y: +y, button: type === 'mouseMoved' && !down ? 'none' : 'left', buttons: down ? 1 : 0, clickCount: 1 });
  }
}
ws.close();
