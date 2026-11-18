import { convertFileSrc } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import { api, errorMessage } from "../api";
import type { Game } from "../types";
import { Cover } from "./Cover";
import { Icon } from "./Icon";
import { ADDABLE_EXTENSIONS, targetFromFile, type LaunchTarget } from "../launchTarget";

interface Props {
  /** Game being edited, or null to add a new manual game. */
  game: Game | null;
  /** Prefilled values when adding (e.g. from a dropped .exe or shortcut). */
  initial?: LaunchTarget;
  /** The game's executable is missing (moved or deleted). */
  missing?: boolean;
  onClose: () => void;
  onSaved: () => void;
}

/** Cover choice: keep what's saved, a newly picked file, or cleared. */
type CoverChoice = { kind: "keep" } | { kind: "new"; path: string } | { kind: "clear" };

export function GameDialog({ game, initial, missing, onClose, onSaved }: Props) {
  const manual = game?.sources.find((s) => s.store === "manual") ?? null;
  const [title, setTitle] = useState(game?.title ?? initial?.title ?? "");
  const [exe, setExe] = useState(manual?.exePath ?? initial?.exePath ?? "");
  const [args, setArgs] = useState(manual?.launchArgs ?? initial?.launchArgs ?? "");
  const [workingDir, setWorkingDir] = useState(manual?.installPath ?? initial?.workingDir ?? "");
  const [cover, setCover] = useState<CoverChoice>({ kind: "keep" });
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const isNew = game === null;
  const editsExe = isNew || manual !== null;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const pickExe = async () => {
    const file = await open({
      title: "Choose the game's executable or shortcut",
      filters: [{ name: "Programs and shortcuts", extensions: ADDABLE_EXTENSIONS }],
    });
    if (typeof file !== "string") return;
    try {
      const t = await targetFromFile(file);
      setExe(t.exePath);
      setArgs(t.launchArgs);
      setWorkingDir(t.workingDir);
      if (!title.trim()) setTitle(t.title);
      setError(null);
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  const pickCover = async () => {
    const file = await open({
      title: "Choose a cover image (portrait, 2:3 works best)",
      filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "webp", "gif", "avif"] }],
    });
    if (typeof file !== "string") return;
    try {
      await api.allowImagePreview(file);
      setCover({ kind: "new", path: file });
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  const save = async () => {
    setError(null);
    setSaving(true);
    try {
      const input = {
        title: title.trim(),
        exePath: exe.trim(),
        launchArgs: args.trim() || null,
        workingDir: workingDir.trim() || null,
      };
      if (isNew) {
        await api.addManualGame(input, cover.kind === "new" ? cover.path : null);
      } else {
        if (title.trim() !== game.title) await api.updateGame(game.id, { title: title.trim() });
        if (
          manual &&
          (input.exePath !== manual.exePath || input.launchArgs !== manual.launchArgs || input.workingDir !== manual.installPath)
        ) {
          await api.updateManualSource(manual.id, input);
        }
        if (cover.kind === "new") await api.setCover(game.id, cover.path);
        if (cover.kind === "clear") await api.setCover(game.id, null);
      }
      onSaved();
      onClose();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setSaving(false);
    }
  };

  const previewPath =
    cover.kind === "new" ? cover.path : cover.kind === "clear" ? null : (game?.coverPath ?? null);

  return (
    <div className="backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <form
        className="dialog"
        onSubmit={(e) => {
          e.preventDefault();
          save();
        }}
      >
        <header>
          <h2>{isNew ? "Add a game" : "Edit game"}</h2>
          <button type="button" className="icon-btn" onClick={onClose} title="Close">
            <Icon name="close" />
          </button>
        </header>

        <div className="dialog-body">
          <div className="dialog-cover">
            <div className="poster">
              {cover.kind === "new" ? (
                <img className="cover-img" src={convertFileSrc(cover.path)} alt="" />
              ) : (
                <Cover path={previewPath} title={title || "New game"} />
              )}
            </div>
            <button type="button" className="btn small" onClick={pickCover}>
              Choose cover…
            </button>
            {(cover.kind === "new" || (cover.kind === "keep" && game?.hasCustomCover)) && (
              <button type="button" className="btn small ghost" onClick={() => setCover({ kind: "clear" })}>
                {game && game.sources.some((s) => s.store !== "manual") ? "Use store cover" : "Remove cover"}
              </button>
            )}
          </div>

          <div className="dialog-fields">
            {missing && manual && (
              <p className="notice">
                Shelf can't find <b>{manual.exePath}</b>. If you moved the game, point Shelf at its new location below.
                If you uninstalled it, you can remove it with right-click → Remove from library. Its playtime stays
                until you do.
              </p>
            )}
            <label>
              Title
              <input value={title} onChange={(e) => setTitle(e.target.value)} placeholder="Game title" autoFocus />
            </label>
            {editsExe && (
              <>
                <label>
                  Executable
                  <div className="row">
                    <input value={exe} onChange={(e) => setExe(e.target.value)} placeholder="C:\Games\…\game.exe" />
                    <button type="button" className="btn" onClick={pickExe}>
                      Browse…
                    </button>
                  </div>
                </label>
                <label>
                  Launch arguments <span className="muted">(optional)</span>
                  <input value={args} onChange={(e) => setArgs(e.target.value)} placeholder='e.g. -windowed "-config=my settings.ini"' />
                </label>
                <label>
                  Start in <span className="muted">(optional)</span>
                  <input value={workingDir} onChange={(e) => setWorkingDir(e.target.value)} placeholder="Same folder as the executable" />
                </label>
              </>
            )}
            {!editsExe && (
              <p className="muted">This game comes from a store, so it's launched through that store's client.</p>
            )}
            {error && <p className="error">{error}</p>}
          </div>
        </div>

        <footer>
          <button type="button" className="btn ghost" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="btn primary" disabled={saving || !title.trim() || (editsExe && !exe.trim())}>
            {isNew ? "Add to library" : "Save"}
          </button>
        </footer>
      </form>
    </div>
  );
}
