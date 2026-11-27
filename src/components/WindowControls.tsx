import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";

// Windows' own caption glyphs (Segoe Fluent Icons on Windows 11, MDL2 Assets on 10).
const GLYPH = { minimize: "", maximize: "", restore: "", close: "" };

/**
 * Minimize, maximize and close for Shelf's custom title bar, in the window's top-right corner.
 * Closing goes through the normal close request, so "close to tray" still applies.
 */
export function WindowControls() {
  const [maximized, setMaximized] = useState(false);

  // Pressing a drag area hands the mouse to Windows to move the window, so the page never sees a
  // normal click there and whatever had focus (a game card) would keep it. Drop focus ourselves.
  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      if ((e.target as HTMLElement | null)?.closest?.("[data-tauri-drag-region]")) {
        (document.activeElement as HTMLElement | null)?.blur?.();
      }
    };
    document.addEventListener("mousedown", onDown, true);
    return () => document.removeEventListener("mousedown", onDown, true);
  }, []);

  useEffect(() => {
    const win = getCurrentWindow();
    const check = () => win.isMaximized().then(setMaximized).catch(() => {});
    check();
    const unlisten = win.onResized(check);
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  const win = getCurrentWindow();
  return (
    <div className="window-controls">
      <button tabIndex={-1} title="Minimize" onClick={() => win.minimize()}>
        {GLYPH.minimize}
      </button>
      <button tabIndex={-1} title={maximized ? "Restore" : "Maximize"} onClick={() => win.toggleMaximize()}>
        {maximized ? GLYPH.restore : GLYPH.maximize}
      </button>
      <button tabIndex={-1} className="close" title="Close" onClick={() => win.close()}>
        {GLYPH.close}
      </button>
    </div>
  );
}
