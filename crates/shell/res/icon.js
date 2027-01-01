// Draws the icon of the program: `node icon.js edgewise.ico [logo.png]`. A squircle, `|x|⁴ + |y|⁴ = 1`, that stands for a screen, with
// the bar at its lower edge. `ui::mark` draws the same inside the program.
const fs = require("fs"), zlib = require("zlib");

const mix = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t);
const [LIGHT, DEEP] = [[0x4c, 0xb4, 0xf5], [0x0f, 0x5f, 0xc4]];
// In parts of the size: where each island of the bar begins and ends, and the height of all of them.
const ISLANDS = [[0.17, 0.36], [0.42, 0.83]], ROW = [0.57, 0.76];

/** Colour and cover of a point, both between 0 and 1. */
function at(x, y) {
  const [u, v] = [2 * x - 1, 2 * y - 1];
  if (u ** 4 + v ** 4 > 1) return null;
  const r = (ROW[1] - ROW[0]) / 2, cy = (ROW[0] + ROW[1]) / 2;
  const white = ISLANDS.some(([a, b]) => Math.hypot(x - Math.min(Math.max(x, a + r), b - r), y - cy) <= r);
  return white ? [255, 255, 255] : mix(LIGHT, DEEP, (x + 2 * y) / 3);
}
function draw(size) {
  const px = Buffer.alloc(size * size * 4), n = size > 64 ? 6 : 12;
  // Small ones fill their square: there is no pixel to give away.
  const edge = size < 32 ? 0 : 0.03;
  for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) {
    let [r, g, b, hits] = [0, 0, 0, 0];
    for (let j = 0; j < n; j++) for (let i = 0; i < n; i++) {
      const place = (v, k) => (((v + (k + 0.5) / n) / size - edge) / (1 - 2 * edge));
      const c = at(place(x, i), place(y, j));
      if (c) [r, g, b, hits] = [r + c[0], g + c[1], b + c[2], hits + 1];
    }
    if (hits) px.set([r / hits, g / hits, b / hits, (255 * hits) / (n * n)].map(Math.round), (y * size + x) * 4);
  }
  return png(size, px);
}
function png(size, px) {
  const chunk = (name, data) => {
    const body = Buffer.concat([Buffer.from(name), data]), out = Buffer.alloc(body.length + 8);
    out.writeUInt32BE(data.length, 0);
    body.copy(out, 4);
    out.writeUInt32BE(zlib.crc32(body), body.length + 4);
    return out;
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(size, 0);
  head.writeUInt32BE(size, 4);
  head.set([8, 6, 0, 0, 0], 8);
  const rows = Array.from({ length: size }, (_, y) => Buffer.concat([Buffer.alloc(1), px.subarray(y * size * 4, (y + 1) * size * 4)]));
  const parts = [chunk("IHDR", head), chunk("IDAT", zlib.deflateSync(Buffer.concat(rows), { level: 9 })), chunk("IEND", Buffer.alloc(0))];
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10]), ...parts]);
}

const [ico, logo] = process.argv.slice(2);
const sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256], pictures = sizes.map(draw);
const list = Buffer.alloc(6 + 16 * sizes.length);
list.writeUInt16LE(1, 2);
list.writeUInt16LE(sizes.length, 4);
let from = list.length;
sizes.forEach((s, i) => {
  const at = 6 + 16 * i;
  list.set([s & 255, s & 255, 0, 0, 0, 0, 32, 0], at);
  list.writeUInt32LE(pictures[i].length, at + 8);
  list.writeUInt32LE(from, at + 12);
  from += pictures[i].length;
});
fs.writeFileSync(ico, Buffer.concat([list, ...pictures]));
if (logo) fs.writeFileSync(logo, draw(512));
