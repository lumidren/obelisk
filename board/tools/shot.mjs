// Captures a page as a JPEG through the Chrome DevTools protocol. No dependencies.
//   node shot.mjs <chrome> <url> <out.jpg> <width> <height> <quality> <profile dir> [options]
// Options, each as key=value:
//   wait=<ms>            wait this long after the page has loaded
//   js=<expression>      evaluate this in the page before the wait (for example a click on a tab)
//   clip=x,y,w,h         capture only this rectangle, in CSS pixels
//   scale=<n>            device pixels per CSS pixel for the capture (default 1)
//   dark=1               emulate prefers-color-scheme: dark
import { spawn } from 'node:child_process';
import { writeFileSync } from 'node:fs';

const [chromePath, url, out, width, height, quality, profile, ...rest] = process.argv.slice(2);
const opt = Object.fromEntries(rest.map((a) => { const i = a.indexOf('='); return [a.slice(0, i), a.slice(i + 1)]; }));
const port = 9400 + Math.floor(Math.random() * 400);
const chrome = spawn(chromePath, ['--headless=new', '--disable-gpu', ...(process.getuid?.() === 0 ? ['--no-sandbox'] : []), '--hide-scrollbars', `--remote-debugging-port=${port}`,
  `--user-data-dir=${profile}`, 'about:blank'], { stdio: 'ignore' });
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

let target;
for (let i = 0; i < 80 && !target; i += 1) {
  await sleep(150);
  try {
    target = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((t) => t.type === 'page');
  } catch { /* Chrome is still starting */ }
}
if (!target) { chrome.kill(); throw new Error('Chrome did not start'); }
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((resolve) => ws.addEventListener('open', resolve));
let seq = 0;
const waiting = new Map();
ws.addEventListener('message', (event) => {
  const msg = JSON.parse(event.data);
  if (msg.id && waiting.has(msg.id)) { waiting.get(msg.id)(msg); waiting.delete(msg.id); }
});
const send = (method, params = {}) => new Promise((resolve) => { seq += 1; waiting.set(seq, resolve); ws.send(JSON.stringify({ id: seq, method, params })); });

const scale = Number(opt.scale || 1);
await send('Page.enable');
await send('Emulation.setDeviceMetricsOverride', { width: Number(width), height: Number(height), deviceScaleFactor: scale, mobile: false });
if (opt.dark) await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }] });
await send('Page.navigate', { url });
for (let i = 0; i < 100; i += 1) {
  await sleep(150);
  const ready = await send('Runtime.evaluate', { expression: "document.readyState === 'complete' && [...document.images].every((i) => i.complete)", returnByValue: true });
  if (ready.result?.result?.value) break;
}
await sleep(200);
if (opt.js) await send('Runtime.evaluate', { expression: opt.js, awaitPromise: true });
if (opt.wait) await sleep(Number(opt.wait));
if (opt.js2) { await send('Runtime.evaluate', { expression: opt.js2, awaitPromise: true }); await sleep(600); }
const shot = { format: 'jpeg', quality: Number(quality) };
if (opt.clip) {
  const [x, y, w, h] = opt.clip.split(',').map(Number);
  shot.clip = { x, y, width: w, height: h, scale: 1 };
}
const reply = await send('Page.captureScreenshot', shot);
writeFileSync(out, Buffer.from(reply.result.data, 'base64'));
ws.close();
chrome.kill();
process.exit(0);
