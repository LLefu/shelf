// Turns the generated mascot art (../source, white backgrounds) into Shelf's icons and images.
// Run with `npm run build` in this folder; then `npx tauri icon branding/app-icon.png` from the
// repo root regenerates the app icons from the app-icon.png written here.
import sharp from "sharp";
import { mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const src = (f) => join(root, "branding", "source", f);
const out = (f) => {
  const p = join(root, f);
  mkdirSync(dirname(p), { recursive: true });
  return p;
};

/** Loads an image as raw RGBA. */
async function load(file) {
  const { data, info } = await sharp(file).ensureAlpha().raw().toBuffer({ resolveWithObject: true });
  return { data, width: info.width, height: info.height };
}

/**
 * Makes the white background transparent: flood-fills from the borders over near-white pixels,
 * so white inside the art (eye highlights) stays. Light edge pixels get partial alpha, and their
 * color is "unmixed" from white so no pale fringe remains.
 */
function removeBackground(img) {
  const { data, width, height } = img;
  const LO = 200; // at or below this (darkest channel), a pixel is fully art
  const HI = 242; // at or above this, fully background
  const isBg = (i) => {
    const r = data[i], g = data[i + 1], b = data[i + 2];
    const mn = Math.min(r, g, b), mx = Math.max(r, g, b);
    return mn > LO && mx - mn < 45;
  };
  const seen = new Uint8Array(width * height);
  // Collects one connected near-white region starting from `seeds`.
  const fill = (seeds) => {
    const region = [];
    const stack = [...seeds];
    while (stack.length) {
      const p = stack.pop();
      if (seen[p] || !isBg(p * 4)) continue;
      seen[p] = 1;
      region.push(p);
      const x = p % width, y = (p - x) / width;
      if (x > 0) stack.push(p - 1);
      if (x < width - 1) stack.push(p + 1);
      if (y > 0) stack.push(p - width);
      if (y < height - 1) stack.push(p + width);
    }
    return region;
  };
  const clear = (region) => {
    for (const p of region) {
      const i = p * 4;
      const mn = Math.min(data[i], data[i + 1], data[i + 2]);
      const a = Math.max(0, Math.min(1, (HI - mn) / (HI - LO)));
      if (a === 0) {
        data[i + 3] = 0;
      } else {
        for (let c = 0; c < 3; c++) data[i + c] = Math.max(0, Math.min(255, Math.round((data[i + c] - (1 - a) * 255) / a)));
        data[i + 3] = Math.round(a * 255);
      }
    }
  };
  // The background around the art…
  const border = [];
  for (let x = 0; x < width; x++) border.push(x, (height - 1) * width + x);
  for (let y = 0; y < height; y++) border.push(y * width, y * width + width - 1);
  clear(fill(border));
  // …and background enclosed by the art (inside a curled tail). Small white areas are part of
  // the art (eye highlights) and stay.
  const minEnclosed = Math.round(width * height * 0.0004);
  for (let p = 0; p < width * height; p++) {
    if (seen[p] || !isBg(p * 4)) continue;
    const region = fill([p]);
    if (region.length >= minEnclosed) clear(region);
  }
  return img;
}

/** Bounding box of visible pixels within [x0, x1). */
function bbox(img, x0 = 0, x1 = img.width) {
  const { data, width, height } = img;
  let left = x1, right = x0 - 1, top = height, bottom = -1;
  for (let y = 0; y < height; y++) {
    for (let x = x0; x < x1; x++) {
      if (data[(y * width + x) * 4 + 3] > 16) {
        if (x < left) left = x;
        if (x > right) right = x;
        if (y < top) top = y;
        if (y > bottom) bottom = y;
      }
    }
  }
  return { left, top, width: right - left + 1, height: bottom - top + 1 };
}

/** Horizontal segments of art separated by fully transparent columns (one per figure). */
function segments(img, minGap = 12) {
  const { data, width, height } = img;
  const filled = [];
  for (let x = 0; x < width; x++) {
    let any = false;
    for (let y = 0; y < height && !any; y++) any = data[(y * width + x) * 4 + 3] > 16;
    filled.push(any);
  }
  const segs = [];
  let start = -1, gap = 0;
  for (let x = 0; x <= width; x++) {
    if (x < width && filled[x]) {
      if (start < 0) start = x;
      gap = 0;
    } else if (start >= 0 && (++gap >= minGap || x === width)) {
      segs.push([start, x - gap + 1]);
      start = -1;
    }
  }
  return segs;
}

const asSharp = (img) => sharp(img.data, { raw: { width: img.width, height: img.height, channels: 4 } });

/** Crops a region and writes it as PNG, scaled to fit `size` (width, or {width,height} box). */
async function save(img, box, file, size) {
  let s = asSharp(img).extract(box);
  if (size) s = s.resize({ width: size.width ?? size, height: size.height, fit: "contain", background: { r: 0, g: 0, b: 0, alpha: 0 } });
  await s.png({ compressionLevel: 9 }).toFile(out(file));
  console.log("wrote", file);
}

/** A square canvas with the region centered and `pad` (fraction) of empty margin. */
async function saveSquare(img, box, file, px, pad) {
  const inner = Math.round(px * (1 - 2 * pad));
  const piece = await asSharp(img)
    .extract(box)
    .resize({ width: inner, height: inner, fit: "contain", background: { r: 0, g: 0, b: 0, alpha: 0 }, kernel: "lanczos3" })
    .png()
    .toBuffer();
  await sharp({ create: { width: px, height: px, channels: 4, background: { r: 0, g: 0, b: 0, alpha: 0 } } })
    .composite([{ input: piece, gravity: "center" }])
    .png({ compressionLevel: 9 })
    .toFile(out(file));
  console.log("wrote", file);
}

// Tray heads: sleeping (left) and awake (right).
const heads = removeBackground(await load(src("tray icons.jpg")));
const [sleepSeg, awakeSeg] = segments(heads);
const sleep = bbox(heads, ...sleepSeg);
const awake = bbox(heads, ...awakeSeg);
for (const [name, box] of [["idle", sleep], ["playing", awake]]) {
  await saveSquare(heads, box, `src-tauri/icons/tray-${name}.png`, 32, 0);
  await saveSquare(heads, box, `src-tauri/icons/tray-${name}@2x.png`, 64, 0);
}
// App icon source (awake head) for `tauri icon`, and the sidebar logo.
await saveSquare(heads, awake, "branding/app-icon.png", 1024, 0.04);
await save(heads, awake, "src/assets/brand/cat-head.png", 128);

// The main mascot on its shelf.
const main = removeBackground(await load(src("Main mascot image.jpg")));
await save(main, bbox(main), "src/assets/brand/mascot.png", 640);

// Empty screens: the cat peeking over the shelf.
const peek = removeBackground(await load(src("Mascot empty page.jpg")));
await save(peek, bbox(peek), "src/assets/brand/cat-peek.png", 720);

// The four poses, each on its own.
const poses = removeBackground(await load(src("Mascot states.jpg")));
const poseSegs = segments(poses, 20);
if (poseSegs.length !== 4) throw new Error(`expected 4 poses, found ${poseSegs.length}`);
const names = ["sleeping", "playing", "curious", "waving"];
for (let i = 0; i < 4; i++) await save(poses, bbox(poses, ...poseSegs[i]), `src/assets/brand/cat-${names[i]}.png`, 360);
