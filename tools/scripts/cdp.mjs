// Controle de uma instância do app via Chrome DevTools Protocol (WebView2 com remote debugging).
// Uso:
//   node --experimental-websocket tools/scripts/cdp.mjs <porta> eval "<expressão JS>"
//   node --experimental-websocket tools/scripts/cdp.mjs <porta> shot <arquivo.png>
import { writeFileSync } from 'node:fs';

const [port, cmd, arg] = process.argv.slice(2);
const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
// CDP_OVERLAY=1 escolhe a janela do indicador "ao vivo"; senão, a janela principal.
const wantOverlay = !!process.env.CDP_OVERLAY;
const page = targets.find((t) => t.type === 'page' && (t.title === 'ArcaCast overlay') === wantOverlay);
if (!page) throw new Error('nenhuma página');
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r, j) => { ws.onopen = r; ws.onerror = j; });
let id = 0;
const pending = new Map();
ws.onmessage = (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id && pending.has(msg.id)) { pending.get(msg.id)(msg); pending.delete(msg.id); }
};
const send = (method, params = {}) => new Promise((r) => { const i = ++id; pending.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });

if (cmd === 'eval') {
  const r = await send('Runtime.evaluate', { expression: arg, awaitPromise: true, returnByValue: true });
  console.log(JSON.stringify(r.result?.result?.value ?? r.result?.exceptionDetails ?? r, null, 2));
} else if (cmd === 'shot') {
  const r = await send('Page.captureScreenshot', { format: 'png' });
  writeFileSync(arg, Buffer.from(r.result.data, 'base64'));
  console.log('ok', arg);
}
ws.close();
