// Makes Shelf's app icon source and tray icons from the brand art.
// Run with `npm run build` in this folder; then `npx tauri icon branding/app-icon.png` from the
// repo root regenerates the app icons from the app-icon.png written here.
import sharp from "sharp";
import { existsSync, mkdirSync } from "node:fs";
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


/** Renders an SVG (Tommy's vector art in src/assets/brand) onto a transparent square. */
async function svgSquare(file, out_, px, pad) {
  const svg = join(root, file);
  const { width, height } = await sharp(svg).metadata();
  const inner = Math.round(px * (1 - 2 * pad));
  const density = Math.min(2400, Math.ceil((72 * inner) / Math.min(width, height)) * 2);
  const piece = await sharp(svg, { density })
    .resize({ width: inner, height: inner, fit: "contain", background: { r: 0, g: 0, b: 0, alpha: 0 }, kernel: "lanczos3" })
    .png()
    .toBuffer();
  await sharp({ create: { width: px, height: px, channels: 4, background: { r: 0, g: 0, b: 0, alpha: 0 } } })
    .composite([{ input: piece, gravity: "center" }])
    .png({ compressionLevel: 9 })
    .toFile(out(out_));
  console.log("wrote", out_, "from", file);
}

// The app's own images are Tommy's SVGs in src/assets/brand, used as is. From them come the
// app icon source for `tauri icon` and the tray icons: awake head while playing, sleeping
// head otherwise.
const AWAKE = "src/assets/brand/cat-head.svg";
const SLEEPING = "src/assets/brand/cat-head-sleeping.svg";
await svgSquare(AWAKE, "branding/app-icon.png", 1024, 0.04);
await svgSquare(AWAKE, "src-tauri/icons/tray-playing.png", 32, 0);
await svgSquare(AWAKE, "src-tauri/icons/tray-playing@2x.png", 64, 0);
if (existsSync(join(root, SLEEPING))) {
  await svgSquare(SLEEPING, "src-tauri/icons/tray-idle.png", 32, 0);
  await svgSquare(SLEEPING, "src-tauri/icons/tray-idle@2x.png", 64, 0);
} else {
  // No vector sleeping head yet: cut it from the generated tray art (left of the two heads).
  console.log(`no ${SLEEPING}; using the sleeping head from "tray icons.jpg"`);
  const heads = removeBackground(await load(src("tray icons.jpg")));
  const sleep = bbox(heads, ...segments(heads)[0]);
  await saveSquare(heads, sleep, "src-tauri/icons/tray-idle.png", 32, 0);
  await saveSquare(heads, sleep, "src-tauri/icons/tray-idle@2x.png", 64, 0);
}
