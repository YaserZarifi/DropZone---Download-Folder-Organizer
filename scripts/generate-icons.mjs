import fs from "node:fs";
import zlib from "node:zlib";

const size = 256;
const crcTable = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
function crc32(buf) { let c = 0xffffffff; for (const b of buf) c = crcTable[(c ^ b) & 255] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; }
function chunk(type, data) {
  const name = Buffer.from(type), length = Buffer.alloc(4), crc = Buffer.alloc(4);
  length.writeUInt32BE(data.length); crc.writeUInt32BE(crc32(Buffer.concat([name, data])));
  return Buffer.concat([length, name, data, crc]);
}
const raw = Buffer.alloc(size * size * 4);
const green = [57, 126, 101, 255], white = [255, 255, 255, 255];
for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) {
  const cx = Math.max(56 - x, 0, x - 199), cy = Math.max(56 - y, 0, y - 199);
  const inside = cx * cx + cy * cy <= 56 * 56;
  const dRing = (x - 124) ** 2 + (y - 151) ** 2 <= 57 ** 2 && (x - 124) ** 2 + (y - 151) ** 2 >= 37 ** 2;
  const dStem = x >= 166 && x <= 187 && y >= 52 && y <= 151;
  const pixel = inside ? (dRing || dStem ? white : green) : [0, 0, 0, 0];
  raw.set(pixel, (y * size + x) * 4);
}
const scanlines = Buffer.alloc((size * 4 + 1) * size);
for (let y = 0; y < size; y++) raw.copy(scanlines, y * (size * 4 + 1) + 1, y * size * 4, (y + 1) * size * 4);
const png = Buffer.concat([Buffer.from([137,80,78,71,13,10,26,10]), chunk("IHDR", Buffer.from([0,0,1,0,0,0,1,0,8,6,0,0,0])), chunk("IDAT", zlib.deflateSync(scanlines)), chunk("IEND", Buffer.alloc(0))]);
fs.mkdirSync(new URL("../src-tauri/icons/", import.meta.url), { recursive: true });
const dir = new URL("../src-tauri/icons/", import.meta.url);
fs.writeFileSync(new URL("icon.png", dir), png);
const icoHeader = Buffer.alloc(22); icoHeader.writeUInt16LE(0, 0); icoHeader.writeUInt16LE(1, 2); icoHeader.writeUInt16LE(1, 4); icoHeader[6] = 0; icoHeader[7] = 0; icoHeader[8] = 0; icoHeader[9] = 0; icoHeader.writeUInt16LE(1, 10); icoHeader.writeUInt16LE(32, 12); icoHeader.writeUInt32LE(png.length, 14); icoHeader.writeUInt32LE(22, 18);
fs.writeFileSync(new URL("icon.ico", dir), Buffer.concat([icoHeader, png]));
const icnsName = Buffer.from("ic08"), icnsLength = Buffer.alloc(4); icnsLength.writeUInt32BE(png.length + 8);
const payload = Buffer.concat([icnsName, icnsLength, png]), icnsHeader = Buffer.concat([Buffer.from("icns"), Buffer.alloc(4)]); icnsHeader.writeUInt32BE(payload.length + 8, 4);
fs.writeFileSync(new URL("icon.icns", dir), Buffer.concat([icnsHeader, payload]));
