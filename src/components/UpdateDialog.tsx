import { Fragment, type ReactNode } from "react";
import changelogSource from "../../CHANGELOG.md?raw";
import type { Updater } from "../updater";
import { Icon } from "./Icon";

/**
 * Sits above Settings in the sidebar while an update is waiting: "What's new" opens the changelog,
 * "Update" installs it right away. While downloading, a progress bar instead.
 */
export function UpdateCard({ updater, gameRunning, onOpen }: { updater: Updater; gameRunning: boolean; onOpen: () => void }) {
  const s = updater.status;
  if (s.kind !== "available" && s.kind !== "downloading") return null;
  const downloading = s.kind === "downloading";
  return (
    <div className="update-card">
      <div className="update-head">
        <span className="update-icon">
          <Icon name="download" size={15} />
        </span>
        <span className="update-text">
          <span className="update-title">{downloading ? "Updating…" : "Update available"}</span>
          <span className="update-sub">Shelf {s.update.version}</span>
        </span>
      </div>
      {downloading ? (
        <div className="update-bar">
          <span
            className={s.progress == null ? "indeterminate" : ""}
            style={s.progress == null ? undefined : { width: `${Math.round(s.progress * 100)}%` }}
          />
        </div>
      ) : (
        <div className="update-actions">
          <button className="btn ghost small" onClick={onOpen}>
            What's new
          </button>
          <button
            className="btn primary small"
            onClick={updater.install}
            disabled={gameRunning}
            title={gameRunning ? "Finish playing first: Shelf has to restart" : "Update and restart Shelf"}
          >
            Update
          </button>
        </div>
      )}
    </div>
  );
}

/** Every release's notes, from the CHANGELOG.md built into this version of Shelf. */
export function ReleaseNotesDialog({ onClose }: { onClose: () => void }) {
  const releases = parseReleases(changelogSource);
  return (
    <div className="backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="dialog changelog-dialog">
        <header>
          <h2>Release notes</h2>
          <p className="muted small">What changed in each version of Shelf.</p>
        </header>
        <div className="changelog-body">
          {releases.length === 0 && <p className="muted">No release notes yet.</p>}
          {releases.map((r) => (
            <section key={r.version} className="release">
              <h2 className="release-title">
                Shelf {r.version}
                {r.date && <span className="muted"> · {formatReleaseDate(r.date)}</span>}
              </h2>
              <Changelog text={r.notes} />
            </section>
          ))}
        </div>
        <footer>
          <button className="btn primary" onClick={onClose}>
            Close
          </button>
        </footer>
      </div>
    </div>
  );
}

/** The released versions in CHANGELOG.md ("## [1.2.3] - 2026-11-27"), newest first; Unreleased is skipped. */
function parseReleases(source: string): { version: string; date: string | null; notes: string }[] {
  const out: { version: string; date: string | null; notes: string }[] = [];
  let current: { version: string; date: string | null; lines: string[] } | null = null;
  for (const line of source.split(/\r?\n/)) {
    const heading = line.match(/^## \[([^\]]+)\](?:\s*-\s*(\S+))?/);
    if (heading) {
      if (current) out.push({ version: current.version, date: current.date, notes: current.lines.join("\n").trim() });
      current = heading[1].toLowerCase() === "unreleased" ? null : { version: heading[1], date: heading[2] ?? null, lines: [] };
    } else if (current) {
      current.lines.push(line);
    }
  }
  if (current) out.push({ version: current.version, date: current.date, notes: current.lines.join("\n").trim() });
  return out;
}

/** "2026-11-27" -> "27 Nov 2026" (in your locale). */
function formatReleaseDate(iso: string): string {
  const d = new Date(`${iso}T12:00:00`);
  return isNaN(d.getTime()) ? iso : d.toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
}

interface Props {
  updater: Updater;
  /** A game is running: restarting Shelf now would interrupt tracking it. */
  gameRunning: boolean;
  onClose: () => void;
}

/** The waiting update's changelog, with "Update and restart". */
export function UpdateDialog({ updater, gameRunning, onClose }: Props) {
  const s = updater.status;
  if (s.kind !== "available" && s.kind !== "downloading" && s.kind !== "error") return null;
  const update = s.kind === "error" ? null : s.update;
  const downloading = s.kind === "downloading";
  return (
    <div className="backdrop" onMouseDown={(e) => e.target === e.currentTarget && !downloading && onClose()}>
      <div className="dialog changelog-dialog">
        <header>
          <h2>{update ? `What's new in Shelf ${update.version}` : "Update failed"}</h2>
          {update && <p className="muted small">You have Shelf {updater.version}.</p>}
        </header>
        <div className="changelog-body">
          {s.kind === "error" ? <p className="error">{s.message}</p> : <Changelog text={update?.body ?? ""} />}
        </div>
        <footer>
          {downloading ? (
            <div className="update-progress">
              <div className="update-bar">
                <span
                  className={s.progress == null ? "indeterminate" : ""}
                  style={s.progress == null ? undefined : { width: `${Math.round(s.progress * 100)}%` }}
                />
              </div>
              <span className="muted small">Downloading… Shelf restarts when it's done.</span>
            </div>
          ) : (
            <>
              {gameRunning && update && <span className="muted small footer-note">Finish playing first: Shelf has to restart.</span>}
              <button className="btn" onClick={onClose}>
                {update ? "Later" : "Close"}
              </button>
              {update && (
                <button className="btn primary" onClick={updater.install} disabled={gameRunning}>
                  Update and restart
                </button>
              )}
            </>
          )}
        </footer>
      </div>
    </div>
  );
}

/** Shown once after restarting into a new version. */
export function UpdatedDialog({ updater }: { updater: Updater }) {
  const notes = updater.justUpdated;
  if (!notes) return null;
  return (
    <div className="backdrop" onMouseDown={(e) => e.target === e.currentTarget && updater.dismissJustUpdated()}>
      <div className="dialog changelog-dialog">
        <header>
          <h2>Shelf is updated to {notes.version}</h2>
          <p className="muted small">Here's what changed.</p>
        </header>
        <div className="changelog-body">
          <Changelog text={notes.notes} />
        </div>
        <footer>
          <button className="btn primary" onClick={updater.dismissJustUpdated}>
            Got it
          </button>
        </footer>
      </div>
    </div>
  );
}

/**
 * Renders a release's changelog (the Markdown from CHANGELOG.md): "###" headings, "-" bullets,
 * paragraphs and **bold**. Plain text otherwise, nothing is rendered as HTML.
 */
export function Changelog({ text }: { text: string }) {
  const blocks: ReactNode[] = [];
  let bullets: string[] = [];
  const flush = () => {
    if (bullets.length) {
      blocks.push(
        <ul key={blocks.length}>
          {bullets.map((b, i) => (
            <li key={i}>{inline(b)}</li>
          ))}
        </ul>,
      );
      bullets = [];
    }
  };
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    const bullet = line.match(/^[-*]\s+(.*)$/);
    if (bullet) {
      bullets.push(bullet[1]);
      continue;
    }
    flush();
    if (!line) continue;
    const heading = line.match(/^#{1,6}\s+(.*)$/);
    blocks.push(heading ? <h3 key={blocks.length}>{inline(heading[1])}</h3> : <p key={blocks.length}>{inline(line)}</p>);
  }
  flush();
  return blocks.length ? <>{blocks}</> : <p className="muted">No changelog for this version.</p>;
}

/** **bold** spans; everything else as text. */
function inline(s: string): ReactNode {
  return s.split(/\*\*(.+?)\*\*/g).map((part, i) => (i % 2 ? <b key={i}>{part}</b> : <Fragment key={i}>{part}</Fragment>));
}
