// Renders a scene written by render3d.py.
//
//   node board/tools/raytrace.mjs scene.json out.png
//
// The light is computed by raytrace.rs, which this file compiles with plain `rustc` into the temp folder when its
// source has changed. Here the scene is flattened to numbers for it, and what comes back goes through a film-like
// tone curve into a PNG. No packages.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

function tracer() {
  const source = path.join(path.dirname(fileURLToPath(import.meta.url)), 'raytrace.rs');
  const tag = createHash('sha256').update(fs.readFileSync(source)).digest('hex').slice(0, 16);
  const exe = path.join(os.tmpdir(), `obelisk-raytrace-${tag}${process.platform === 'win32' ? '.exe' : ''}`);
  if (!fs.existsSync(exe)) execFileSync('rustc', ['--edition', '2021', '-C', 'opt-level=3', '-C', 'target-cpu=native', '--crate-name', 'raytrace', '-o', exe, source], { stdio: 'inherit' });
  return exe;
}

function writePng(file, width, height, rgb) {
  const crcTable = new Int32Array(256).map((_, n) => { let c = n; for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c; });
  const crc = (buf) => { let c = -1; for (const b of buf) c = crcTable[(c ^ b) & 255] ^ (c >>> 8); return (c ^ -1) >>> 0; };
  const chunk = (type, data) => {
    const head = Buffer.alloc(8); head.writeUInt32BE(data.length, 0); head.write(type, 4, 'latin1');
    const tail = Buffer.alloc(4); tail.writeUInt32BE(crc(Buffer.concat([head.subarray(4), data])), 0);
    return Buffer.concat([head, data, tail]);
  };
  const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(width, 0); ihdr.writeUInt32BE(height, 4); ihdr[8] = 8; ihdr[9] = 2;
  const raw = Buffer.alloc((width * 3 + 1) * height);
  for (let y = 0; y < height; y += 1) Buffer.from(rgb.buffer, rgb.byteOffset + y * width * 3, width * 3).copy(raw, y * (width * 3 + 1) + 1);
  fs.writeFileSync(file, Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ihdr), chunk('IDAT', zlib.deflateSync(raw, { level: 6 })), chunk('IEND', Buffer.alloc(0))]));
}

const [sceneFile, outFile] = process.argv.slice(2);
const scene = JSON.parse(fs.readFileSync(sceneFile, 'utf8'));
const dir = path.dirname(sceneFile);
const { width, height, spp, ambient, floor, mask, camera } = scene;
const threads = Math.max(1, Math.min(scene.threads || 8, os.cpus().length - 2));
const started = Date.now();
const numbers = [width, height, spp, threads, scene.clamp || 14, scene.emit || 3, ambient.top, ambient.horizon,
  floor.z, floor.albedo, floor.rough, floor.coat, floor.fade, floor.sky, floor.center,
  mask.base, mask.copper, mask.silk, mask.gold, mask.rough, mask.coat, mask.goldRough, mask.bump,
  camera.pos, camera.target, camera.fov, camera.aperture,
  scene.lights.length, scene.lights.map((l) => [l.dir, l.half, l.rad]),
  scene.glows.length, scene.glows.map((g) => [g.pos, g.color, g.power, g.reach]),
  scene.boards.length, scene.boards.map((b) => [b.ox, b.oy, b.h, b.scale, b.map, b.decalLow, b.decalHigh])].flat(Infinity);
const numFile = sceneFile.replace(/\.json$/, '.num'), lightFile = sceneFile.replace(/\.json$/, '.f32');
fs.writeFileSync(numFile, `${numbers.join(' ')}\n${scene.textures.join('\n')}\n`);
execFileSync(tracer(), [dir, numFile, path.join(dir, scene.triangles), lightFile], { stdio: 'inherit' });
const raw = fs.readFileSync(lightFile);
const accum = new Float32Array(raw.buffer, raw.byteOffset, raw.byteLength / 4);
fs.unlinkSync(lightFile);
// filmic tone curve, then sRGB
const out = new Uint8Array(width * height * 3);
const ex = scene.exposure || 1;
for (let i = 0; i < accum.length; i += 1) {
  const x = accum[i] * ex;
  let y = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
  y = y < 0 ? 0 : y > 1 ? 1 : y;
  out[i] = Math.round(255 * (y <= 0.0031308 ? 12.92 * y : 1.055 * y ** (1 / 2.4) - 0.055));
}
writePng(outFile, width, height, out);
console.log(`${path.basename(outFile)}  ${width}x${height}  ${spp} spp  ${((Date.now() - started) / 1000).toFixed(1)} s`);
