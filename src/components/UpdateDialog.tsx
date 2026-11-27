import { Fragment, type ReactNode } from "react";
import type { Updater } from "../updater";
import { Icon } from "./Icon";

/** Small card in the sidebar while an update is waiting. Calm: no motion, one line and a button. */
export function UpdateCard({ updater, onOpen }: { updater: Updater; onOpen: () => void }) {
  const s = updater.status;
  if (s.kind !== "available" && s.kind !== "downloading") return null;
  return (
    <button className="update-card" onClick={onOpen}>
      <span className="update-icon">
        <Icon name="download" size={15} />
      </span>
      <span className="update-text">
        <span className="update-title">{s.kind === "downloading" ? "Updating…" : "Update available"}</span>
        <span className="update-sub">Shelf {s.update.version} · What's new</span>
      </span>
    </button>
  );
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
