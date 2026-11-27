import { getVersion } from "@tauri-apps/api/app";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { useCallback, useEffect, useRef, useState } from "react";
import { api, errorMessage } from "./api";

/** Every release with its changelog. */
export const RELEASES_URL = "https://github.com/LLefu/shelf/releases";

/** First automatic check this long after startup (the library sync goes first), then every few hours. */
const FIRST_CHECK_MS = 20_000;
const CHECK_EVERY_MS = 6 * 60 * 60 * 1000;
/** Setting that carries an update's changelog across the restart into it. */
const UPDATED_TO = "updatedTo";

export type UpdateStatus =
  | { kind: "idle" }
  | { kind: "checking" }
  | { kind: "upToDate" }
  | { kind: "available"; update: Update }
  | { kind: "downloading"; update: Update; progress: number | null }
  | { kind: "error"; message: string };

/** A release's changelog, shown before updating and once after. */
export interface ReleaseNotes {
  version: string;
  notes: string;
}

/**
 * Checks GitHub Releases for a newer Shelf (signed builds only; the updater refuses anything else),
 * downloads and installs it, and restarts into it.
 */
export function useUpdater() {
  const [version, setVersion] = useState("");
  const [status, setStatus] = useState<UpdateStatus>({ kind: "idle" });
  const [justUpdated, setJustUpdated] = useState<ReleaseNotes | null>(null);
  const statusRef = useRef(status);
  statusRef.current = status;

  const checkNow = useCallback(async (manual: boolean) => {
    const busy = statusRef.current.kind;
    if (busy === "checking" || busy === "downloading") return;
    if (manual) setStatus({ kind: "checking" });
    try {
      const update = await check();
      setStatus(update ? { kind: "available", update } : { kind: "upToDate" });
    } catch (e) {
      // Automatic checks stay quiet (offline, GitHub down); a check you asked for says why.
      setStatus(manual ? { kind: "error", message: errorMessage(e) } : { kind: "idle" });
    }
  }, []);

  useEffect(() => {
    getVersion()
      .then((current) => {
        setVersion(current);
        // Just restarted into an update: show its changelog once.
        api
          .getSettings()
          .then((s) => {
            const saved = s[UPDATED_TO];
            if (!saved) return;
            api.setSetting(UPDATED_TO, "").catch(() => {});
            const notes = JSON.parse(saved) as ReleaseNotes;
            if (notes.version === current) setJustUpdated(notes);
          })
          .catch(() => {});
      })
      .catch(() => {});

    // Dev builds aren't released, so they don't look for updates on their own.
    if (import.meta.env.DEV) return;
    const first = setTimeout(() => checkNow(false), FIRST_CHECK_MS);
    const every = setInterval(() => {
      if (statusRef.current.kind !== "available") checkNow(false);
    }, CHECK_EVERY_MS);
    return () => {
      clearTimeout(first);
      clearInterval(every);
    };
  }, [checkNow]);

  /** Downloads and installs the available update, then restarts Shelf into it. */
  const install = useCallback(async () => {
    const s = statusRef.current;
    if (s.kind !== "available") return;
    const { update } = s;
    setStatus({ kind: "downloading", update, progress: null });
    try {
      await api.setSetting(UPDATED_TO, JSON.stringify({ version: update.version, notes: update.body ?? "" } satisfies ReleaseNotes));
      let total = 0;
      let done = 0;
      await update.downloadAndInstall((e) => {
        if (e.event === "Started") total = e.data.contentLength ?? 0;
        else if (e.event === "Progress") {
          done += e.data.chunkLength;
          setStatus({ kind: "downloading", update, progress: total ? Math.min(1, done / total) : null });
        }
      });
      // On Windows the installer closes Shelf itself; elsewhere, restart into the new version.
      await relaunch();
    } catch (e) {
      api.setSetting(UPDATED_TO, "").catch(() => {});
      setStatus({ kind: "error", message: errorMessage(e) });
    }
  }, []);

  return { version, status, checkNow, install, justUpdated, dismissJustUpdated: () => setJustUpdated(null) };
}

export type Updater = ReturnType<typeof useUpdater>;
