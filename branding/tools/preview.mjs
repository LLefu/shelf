// Preview sheet: the outputs on dark and light backgrounds, tray icons at real sizes (16/24/32).
import sharp from "sharp";
const R = "../../";
const S = process.argv[2];
const items = [
  ["src/assets/brand/mascot.png", 300], ["src/assets/brand/cat-peek.png", 360],
  ["src/assets/brand/cat-sleeping.png", 150], ["src/assets/brand/cat-playing.png", 150],
  ["src/assets/brand/cat-curious.png", 150], ["src/assets/brand/cat-waving.png", 150],
];
const tray = ["src-tauri/icons/tray-idle.png", "src-tauri/icons/tray-playing.png"];
const W = 1500, H = 760;
const comps = [];
for (const [bg, y0] of [["#12141a", 0], ["#f3f3f3", H / 2]]) {
  comps.push({ input: { create: { width: W, height: H / 2, channels: 4, background: bg } }, left: 0, top: y0 });
  let x = 20;
  for (const [f, w] of items) {
    const buf = await sharp(R + f).resize({ width: w }).toBuffer();
    comps.push({ input: buf, left: x, top: y0 + 40 });
    x += w + 20;
  }
  let tx = 20;
  for (const f of tray) for (const s of [16, 24, 32]) {
    const buf = await sharp(R + f).resize(s, s).toBuffer();
    comps.push({ input: buf, left: tx, top: y0 + 300 });
    tx += s + 14;
  }
  const big = await sharp(R + "branding/app-icon.png").resize(64, 64).toBuffer();
  comps.push({ input: big, left: tx + 30, top: y0 + 280 });
}
await sharp({ create: { width: W, height: H, channels: 4, background: "#000" } }).composite(comps).png().toFile(S);
console.log("ok");
