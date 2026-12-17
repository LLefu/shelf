import { convertFileSrc } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Fragment, useEffect, useRef, useState } from "react";
import { api } from "../api";
import { STORES, canInstall, formatLastPlayed, formatPlaytime, installSources, installStore } from "../stores";
import type { Game, GameDetails, GameSessions, QuitState, TagField } from "../types";
import { DlcSection } from "./DlcSection";
import { FriendsSection } from "./FriendsSection";
import { Icon } from "./Icon";
import { StoreIcon } from "./StoreIcon";

interface Props {
  game: Game;
  running: boolean;
  quitState?: QuitState;
  /** Name of the view "back" returns to, e.g. "All games". */
  backLabel: string;
  onBack: () => void;
  /** Plays or installs; (x, y) is where to ask which store when several can install it. */
  onLaunch: (game: Game, x?: number, y?: number) => void;
  onLaunchSource: (game: Game, sourceId: number) => void;
  onQuit: (game: Game) => void;
  onForceQuit: (game: Game) => void;
  onToggleFavorite: (game: Game) => void;
  onMenu: (game: Game, x: number, y: number) => void;
  /** Shows a failed action (e.g. a store app that isn't installed). */
  onError: (e: unknown) => void;
  /** Opens the library filtered to a genre, developer or publisher. */
  onTag: (field: TagField, value: string) => void;
}

/** A game's own page: banner, stats, the stores you own it on, Steam friends who have it, store info and your sessions. */
export function GameDetail(props: Props) {
  const { game, running, backLabel, onBack, onMenu, onToggleFavorite } = props;
  const [details, setDetails] = useState<GameDetails | null>(null);
  const [loading, setLoading] = useState(true);
  const [sessions, setSessions] = useState<GameSessions | null>(null);
  const sessionsRef = useRef<HTMLElement>(null);

  useEffect(() => {
    let live = true;
    setDetails(null);
    setLoading(true);
    api
      .gameDetails(game.id)
      .then((d) => live && setDetails(d))
      .catch(() => {})
      .finally(() => live && setLoading(false));
    return () => {
      live = false;
    };
  }, [game.id]);

  // Reloaded when a session starts or ends.
  useEffect(() => {
    let live = true;
    api
      .gameSessions(game.id)
      .then((s) => live && setSessions(s))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [game.id, running, game.lastPlayed]);

  // Escape goes back to where the page was opened from, unless a menu or dialog is open.
  // (The mouse's back/forward buttons are Shelf-wide history, handled in App.)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.target instanceof HTMLInputElement) return;
      if (document.querySelector(".backdrop, .menu")) return;
      onBack();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onBack]);

  // The banner art sits behind the scroll area (so it also runs under the scrollbar) and is moved
  // along with the scroll position.
  const artRef = useRef<HTMLDivElement>(null);

  return (
    <div className="detail">
      <HeroArt game={game} details={details} artRef={artRef} />
      <div
        className="detail-scroll"
        onScroll={(e) => {
          if (artRef.current) artRef.current.style.transform = `translateY(${-e.currentTarget.scrollTop}px)`;
        }}
      >
      {/* Pinned to the top while scrolling. */}
      <div className="detail-back-bar">
        {/* The window's drag strip on this page (the title bar's height), behind the back button. */}
        <div className="detail-drag" data-tauri-drag-region />
        <button className="detail-back" onClick={onBack}>
          <Icon name="back" size={14} /> {backLabel}
        </button>
      </div>
      <Hero
        game={game}
        details={details}
        actions={
          <>
            <PrimaryAction {...props} />
            <button
              className={`btn icon-only${game.favorite ? " on" : ""}`}
              title={game.favorite ? "Remove from favorites" : "Add to favorites"}
              onClick={() => onToggleFavorite(game)}
            >
              <Icon name={game.favorite ? "star-filled" : "star"} size={18} />
            </button>
            <button
              className="btn icon-only"
              title="More"
              onClick={(e) => {
                const r = e.currentTarget.getBoundingClientRect();
                onMenu(game, r.left, r.bottom + 6);
              }}
            >
              <Icon name="more" size={18} />
            </button>
          </>
        }
      />

      <div className="detail-body">
        <Stats
          game={game}
          running={running}
          sessions={sessions}
          // Only clickable when there are sessions to scroll to.
          onShowSessions={
            sessions && sessions.count > 0
              ? () => sessionsRef.current?.scrollIntoView({ behavior: "smooth", block: "start" })
              : undefined
          }
          onOpenAchievements={
            game.sources.some((s) => s.store === "steam" && !s.variant)
              ? () => api.openAchievements(game.id).catch(props.onError)
              : undefined
          }
        />
        <div className="detail-columns">
          <div className="detail-main">
            <About details={details} loading={loading} onTag={props.onTag} />
            <Sessions sessions={sessions} sectionRef={sessionsRef} />
          </div>
          <aside className="detail-side">
            <Copies {...props} />
            <DlcSection game={game} onError={props.onError} />
            <FriendsSection game={game} onError={props.onError} />
          </aside>
        </div>
      </div>
      </div>
    </div>
  );
}

// ---------- banner ----------

/** The banner image, behind the page. */
function HeroArt({
  game,
  details,
  artRef,
}: {
  game: Game;
  details: GameDetails | null;
  artRef: React.RefObject<HTMLDivElement | null>;
}) {
  const [heroLoaded, setHeroLoaded] = useState(false);
  useEffect(() => setHeroLoaded(false), [game.id]);
  const hero = details?.heroPath;
  return (
    <div className="detail-backdrop" ref={artRef}>
      {/* Without a banner, the cover blurred into a backdrop. */}
      {game.coverPath && !hero && (
        <img className="hero-art blurred" src={convertFileSrc(game.coverPath)} alt="" draggable={false} />
      )}
      {hero && (
        <img
          className={`hero-art${heroLoaded ? " loaded" : ""}`}
          src={convertFileSrc(hero)}
          alt=""
          draggable={false}
          onLoad={() => setHeroLoaded(true)}
        />
      )}
      <div className="hero-fade" />
    </div>
  );
}

/** The banner's foreground: logo (or title) and the buttons. */
function Hero({ game, details, actions }: { game: Game; details: GameDetails | null; actions: React.ReactNode }) {
  const [logoFailed, setLogoFailed] = useState(false);
  useEffect(() => setLogoFailed(false), [game.id]);
  const logo = details?.logoPath && !logoFailed ? details.logoPath : null;
  return (
    <header className="detail-hero">
      <div className="hero-content">
        {logo ? (
          <img className="hero-logo" src={convertFileSrc(logo)} alt={game.title} draggable={false} onError={() => setLogoFailed(true)} />
        ) : (
          <h1 className="hero-title">{game.title}</h1>
        )}
        <div className="hero-actions">{actions}</div>
      </div>
    </header>
  );
}

/** Play, Quit (Closing… / Force quit) or Install, like the card. */
function PrimaryAction({ game, running, quitState, onLaunch, onQuit, onForceQuit }: Props) {
  if (running) {
    if (quitState === "stuck")
      return (
        <button className="btn danger big" onClick={() => onForceQuit(game)}>
          <Icon name="stop" size={16} /> Force quit
        </button>
      );
    if (quitState === "closing")
      return (
        <button className="btn big" disabled>
          <span className="spinner" /> Closing…
        </button>
      );
    return (
      <button className="btn big quit" onClick={() => onQuit(game)}>
        <Icon name="stop" size={16} /> Quit
      </button>
    );
  }
  if (game.installed)
    return (
      <button className="btn primary big" onClick={() => onLaunch(game)}>
        <Icon name="play" size={16} /> Play
      </button>
    );
  if (canInstall(game)) {
    const several = installSources(game).length > 1;
    return (
      <button
        className="btn primary big"
        onClick={(e) => {
          const r = e.currentTarget.getBoundingClientRect();
          onLaunch(game, r.left, r.bottom + 6);
        }}
      >
        <Icon name="download" size={16} /> {several ? "Install…" : `Install via ${STORES[installStore(game)!].name}`}
      </button>
    );
  }
  return (
    <button className="btn big" onClick={() => onLaunch(game)}>
      Not installed
    </button>
  );
}

// ---------- stats ----------

function Stats({
  game,
  running,
  sessions,
  onShowSessions,
  onOpenAchievements,
}: {
  game: Game;
  running: boolean;
  sessions: GameSessions | null;
  onShowSessions?: () => void;
  onOpenAchievements?: () => void;
}) {
  const a = game.achievements;
  return (
    <div className="detail-stats">
      <Stat
        label="Played"
        value={game.playtimeMinutes > 0 ? formatPlaytime(game.playtimeMinutes) : "Not yet"}
        onClick={onShowSessions}
        hint="See your sessions"
      />
      <Stat
        label="Last played"
        value={running ? "Playing now" : formatLastPlayed(game.lastPlayed)}
        onClick={onShowSessions}
        hint="See your sessions"
      />
      <Stat
        label="Sessions in Shelf"
        value={sessions ? String(sessions.count) : "–"}
        sub={sessions?.firstPlayed ? `since ${formatDate(sessions.firstPlayed)}` : undefined}
        onClick={onShowSessions}
        hint="See your sessions"
      />
      {a && a.total > 0 && (
        <Stat
          label="Achievements"
          value={`${a.unlocked} / ${a.total}`}
          onClick={onOpenAchievements}
          hint="Open your achievements in Steam"
          external
        >
          <div className="stat-bar">
            <span style={{ width: `${(100 * a.unlocked) / a.total}%` }} />
          </div>
        </Stat>
      )}
    </div>
  );
}

/** A stat tile; with `onClick` it's a button that shows what it does on hover. */
function Stat({
  label,
  value,
  sub,
  children,
  onClick,
  hint,
  external,
}: {
  label: string;
  value: string;
  sub?: string;
  children?: React.ReactNode;
  onClick?: () => void;
  hint?: string;
  /** Opens something outside Shelf (another app or the browser). */
  external?: boolean;
}) {
  const body = (
    <>
      <div className="stat-label">
        {label}
        {onClick && <Icon name={external ? "external" : "arrow"} size={12} />}
      </div>
      <div className="stat-value">{value}</div>
      {sub && <div className="stat-sub">{sub}</div>}
      {children}
    </>
  );
  return onClick ? (
    <button className="stat clickable" onClick={onClick} title={hint}>
      {body}
    </button>
  ) : (
    <div className="stat">{body}</div>
  );
}

// ---------- copies per store ----------

/** The store app a copy opens in, for hints. */
const STORE_APP: Record<string, string> = {
  steam: "Steam",
  gog: "GOG Galaxy",
  epic: "the Epic Games Launcher",
  ea: "the EA app",
  ubisoft: "Ubisoft Connect",
  battlenet: "Battle.net",
};

function Copies({ game, running, onLaunchSource, onError }: Props) {
  const copies = game.sources.filter((s) => !s.variant);
  const tests = game.sources.filter((s) => s.variant);
  const installedCount = copies.filter((s) => s.installed).length;
  return (
    <section className="detail-section">
      <h2>{copies.length === 1 ? "Your copy" : "Your copies"}</h2>
      <div className="copies">
        {copies.map((s) => (
          <div
            key={s.id}
            className={`copy${s.store !== "manual" ? " clickable" : ""}`}
            role={s.store !== "manual" ? "button" : undefined}
            tabIndex={s.store !== "manual" ? 0 : undefined}
            title={s.store !== "manual" ? `Open in ${STORE_APP[s.store]}` : undefined}
            onClick={() => s.store !== "manual" && api.openInStore(s.id).catch(onError)}
            onKeyDown={(e) => {
              if (s.store !== "manual" && (e.key === "Enter" || e.key === " ")) {
                e.preventDefault();
                api.openInStore(s.id).catch(onError);
              }
            }}
          >
            <StoreIcon store={s.store} size={18} />
            <div className="copy-info">
              <div className="copy-name">
                {STORES[s.store].name}
                {s.store !== "manual" && <Icon name="external" size={11} />}
              </div>
              <div className="copy-meta">
                {s.installed ? (
                  <button
                    className="link ok"
                    title="Open the game's folder"
                    onClick={(e) => {
                      e.stopPropagation();
                      api.openGameLocation(game.id).catch(onError);
                    }}
                    onKeyDown={(e) => e.stopPropagation()}
                  >
                    Installed
                  </button>
                ) : (
                  "Not installed"
                )}
                {s.ownership === "family" && " · Steam Family"}
              </div>
            </div>
            <div className="copy-time">{s.playtimeMinutes > 0 ? formatPlaytime(s.playtimeMinutes) : ""}</div>
            {/* With several installed copies, pick which one to start. */}
            {installedCount > 1 && s.installed && !running && (
              <button
                className="btn small"
                onClick={(e) => {
                  e.stopPropagation();
                  onLaunchSource(game, s.id);
                }}
                onKeyDown={(e) => e.stopPropagation()}
                title={`Play via ${STORES[s.store].name}`}
              >
                <Icon name="play" size={12} />
              </button>
            )}
          </div>
        ))}
        {tests.map((s) => (
          <div key={s.id} className="copy test">
            <StoreIcon store={s.store} size={18} />
            <div className="copy-info">
              <div className="copy-name">{s.storeTitle ?? STORES[s.store].name}</div>
              <div className="copy-meta">Test build · counts toward playtime</div>
            </div>
            <div className="copy-time">{s.playtimeMinutes > 0 ? formatPlaytime(s.playtimeMinutes) : ""}</div>
          </div>
        ))}
      </div>
    </section>
  );
}

// ---------- about ----------

function About({ details, loading, onTag }: { details: GameDetails | null; loading: boolean; onTag: Props["onTag"] }) {
  if (loading && !details)
    return (
      <section className="detail-section">
        <h2>About</h2>
        <div className="skeleton" />
        <div className="skeleton short" />
      </section>
    );
  if (!details?.found) return null;
  // Each name opens your library filtered to it.
  const names = (field: TagField, list: string[]) =>
    list.map((name, i) => (
      <Fragment key={name}>
        {i > 0 && ", "}
        <button className="link" onClick={() => onTag(field, name)} title={`Your games by ${name}`}>
          {name}
        </button>
      </Fragment>
    ));
  const facts: [string, React.ReactNode][] = [];
  if (details.developers.length) facts.push([details.developers.length > 1 ? "Developers" : "Developer", names("developer", details.developers)]);
  if (details.publishers.length) facts.push([details.publishers.length > 1 ? "Publishers" : "Publisher", names("publisher", details.publishers)]);
  if (details.releaseDate) facts.push(["Released", details.releaseDate]);
  return (
    <section className="detail-section">
      <h2>About</h2>
      {details.description && <p className="detail-description">{details.description}</p>}
      {(facts.length > 0 || details.genres.length > 0 || details.metacritic) && (
        <dl className="facts">
          {facts.map(([k, v]) => (
            <div key={k}>
              <dt>{k}</dt>
              <dd>{v}</dd>
            </div>
          ))}
          {details.genres.length > 0 && (
            <div className="wide">
              <dt>Genres</dt>
              <dd className="chips">
                {details.genres.map((g) => (
                  <button key={g} className="chip clickable" onClick={() => onTag("genre", g)} title={`Your ${g} games`}>
                    {g}
                  </button>
                ))}
              </dd>
            </div>
          )}
          {details.metacritic != null && (
            <div>
              <dt>Metacritic</dt>
              <dd>
                {details.metacriticUrl ? (
                  <button
                    className={`metacritic clickable ${details.metacritic >= 75 ? "good" : details.metacritic >= 50 ? "mixed" : "bad"}`}
                    onClick={() => openUrl(details.metacriticUrl!)}
                    title="Open on Metacritic"
                  >
                    {details.metacritic}
                    <Icon name="external" size={11} />
                  </button>
                ) : (
                  <span className={`metacritic ${details.metacritic >= 75 ? "good" : details.metacritic >= 50 ? "mixed" : "bad"}`}>
                    {details.metacritic}
                  </span>
                )}
              </dd>
            </div>
          )}
        </dl>
      )}
    </section>
  );
}

// ---------- sessions ----------

function Sessions({ sessions, sectionRef }: { sessions: GameSessions | null; sectionRef: React.RefObject<HTMLElement | null> }) {
  if (!sessions) return null;
  return (
    <section className="detail-section" ref={sectionRef}>
      <h2>Your sessions</h2>
      {sessions.recent.length === 0 ? (
        <p className="muted">No sessions yet. Shelf records one every time you play this game.</p>
      ) : (
        <div className="sessions">
          {sessions.recent.map((s) => (
            <div key={s.startedAt} className="session">
              <span className="session-date">{formatDate(s.startedAt, true)}</span>
              <span className="session-time">
                {formatTime(s.startedAt)} – {formatTime(s.endedAt)}
              </span>
              {s.store && <StoreIcon store={s.store} size={13} />}
              <span className="session-length">{formatDuration(s.endedAt - s.startedAt)}</span>
            </div>
          ))}
          {sessions.count > sessions.recent.length && (
            <p className="muted small">
              {sessions.count - sessions.recent.length} earlier {sessions.count - sessions.recent.length === 1 ? "session" : "sessions"} ·{" "}
              {formatDuration(sessions.totalSeconds)} in total
            </p>
          )}
        </div>
      )}
    </section>
  );
}

// ---------- formatting ----------

/** "26 Nov" (or "26 Nov 2025" in another year); with `weekday`, "Wed 26 Nov". */
function formatDate(ts: number, weekday = false): string {
  const d = new Date(ts * 1000);
  const sameYear = d.getFullYear() === new Date().getFullYear();
  return d.toLocaleDateString(undefined, {
    weekday: weekday ? "short" : undefined,
    day: "numeric",
    month: "short",
    year: sameYear ? undefined : "numeric",
  });
}

function formatTime(ts: number): string {
  return new Date(ts * 1000).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
}

function formatDuration(seconds: number): string {
  const minutes = Math.round(seconds / 60);
  return minutes < 1 ? "< 1 min" : formatPlaytime(minutes);
}
