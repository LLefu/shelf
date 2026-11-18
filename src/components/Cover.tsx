import { convertFileSrc } from "@tauri-apps/api/core";
import { useState } from "react";

/** Poster image, or a generated placeholder when there's no art (or it fails to load). */
export function Cover({ path, title }: { path: string | null; title: string }) {
  const [failed, setFailed] = useState<string | null>(null);
  if (path && failed !== path) {
    return (
      <img
        className="cover-img"
        src={convertFileSrc(path)}
        alt=""
        loading="lazy"
        draggable={false}
        onError={() => setFailed(path)}
      />
    );
  }
  const hue = hash(title) % 360;
  return (
    <div
      className="cover-placeholder"
      style={{
        background: `linear-gradient(160deg, hsl(${hue} 45% 30%), hsl(${(hue + 40) % 360} 50% 14%))`,
      }}
    >
      <span>{title}</span>
    </div>
  );
}

function hash(s: string): number {
  let h = 0;
  for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) | 0;
  return Math.abs(h);
}
