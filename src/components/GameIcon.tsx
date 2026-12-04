import { convertFileSrc } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import type { Game } from "../types";
import { Cover } from "./Cover";

/** Square thumbnails already made, by cover path and pixel size. */
const cache = new Map<string, Promise<ImageBitmap>>();

/**
 * A game's small square icon: Steam's own icon, else one from SteamGridDB, else a square cut from
 * the middle of its cover.
 */
export function GameIcon({ game, size }: { game: Game; size: number }) {
  const [iconFailed, setIconFailed] = useState<string | null>(null);
  const { iconUrl } = game;
  if (iconUrl && iconFailed !== iconUrl) {
    return <img className="game-icon" src={iconUrl} alt="" width={size} height={size} draggable={false} onError={() => setIconFailed(iconUrl)} />;
  }
  // SteamGridDB icons can be large, so they're resampled like covers (the square crop keeps them whole).
  return <CoverIcon key={game.iconPath ?? game.coverPath ?? ""} path={game.iconPath ?? game.coverPath} title={game.title} size={size} />;
}

function CoverIcon({ path, title, size }: { path: string | null; title: string; size: number }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const px = Math.round(size * (window.devicePixelRatio || 1));

  useEffect(() => {
    if (!path) return;
    let live = true;
    thumbnail(path, px)
      .then((bitmap) => {
        const c = canvas.current;
        if (!live || !c) return;
        c.getContext("2d")?.drawImage(bitmap, 0, 0);
      })
      .catch(() => live && setFailed(path));
    return () => {
      live = false;
    };
  }, [path, px]);

  if (!path || failed === path) return <Cover path={null} title={title} />;
  return <canvas ref={canvas} width={px} height={px} style={{ width: size, height: size, display: "block" }} />;
}

function thumbnail(path: string, px: number): Promise<ImageBitmap> {
  const key = `${px}:${path}`;
  let bitmap = cache.get(key);
  if (!bitmap) {
    bitmap = load(convertFileSrc(path)).then((img) => {
      const side = Math.min(img.naturalWidth, img.naturalHeight);
      const x = (img.naturalWidth - side) / 2;
      const y = (img.naturalHeight - side) / 2;
      return createImageBitmap(img, x, y, side, side, { resizeWidth: px, resizeHeight: px, resizeQuality: "high" });
    });
    bitmap.catch(() => cache.delete(key));
    cache.set(key, bitmap);
  }
  return bitmap;
}

function load(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = reject;
    img.src = src;
  });
}
