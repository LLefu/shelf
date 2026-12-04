import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { api } from "../api";
import { formatLastPlayed, formatPlaytime } from "../stores";
import { mockActivity } from "../mockActivity";
import type { ActivityData, Game, PlayedSession } from "../types";
import { Cover } from "./Cover";
import { GameIcon } from "./GameIcon";
import { Icon } from "./Icon";
import { OnlineFriends } from "./OnlineFriends";
import { StoreIcon } from "./StoreIcon";

interface Props {
  games: Game[];
  /** Running games -> session start (unix seconds). */
  running: Map<number, number>;
  onOpen: (game: Game) => void;
  /** Plays or installs; (x, y) is where to ask which store when several can install it. */
  onLaunch: (game: Game, x?: number, y?: number) => void;
  /** Opens the library: all of it, sorted by most played, or one of the built-in selections. */
  onLibrary: (target: LibraryTarget) => void;
}

/** Where Home's library tiles go. */
export type LibraryTarget = "all" | "most-played" | "never-played" | "achievements";

/**
 * The home page: what you played last, Steam friends online, this week and what's new, your library at a glance, most
 * played and nearly finished games, then your activity in a chosen period (from Shelf's own
 * session tracking). Uses the full width; pairs stack on narrow windows.
 */
/** Dev builds can swap the activity data for generated sessions (remembered in this browser). */
const MOCK_KEY = "shelf.mockActivity";
function readMockFlag(): boolean {
  try {
    return import.meta.env.DEV && localStorage.getItem(MOCK_KEY) === "1";
  } catch {
    return false;
  }
}

/** Loads sessions since a time (unix seconds): Shelf's own, or mock ones in dev. */
type LoadActivity = (since: number) => Promise<ActivityData>;

export function HomePage({ games, running, onOpen, onLaunch, onLibrary }: Props) {
  const [mock, setMock] = useState(readMockFlag);
  const load: LoadActivity = useCallback(
    (since: number) => (mock ? Promise.resolve(mockActivity(games, since)) : api.activity(since)),
    [mock, games],
  );
  const toggleMock = (on: boolean) => {
    setMock(on);
    try {
      localStorage.setItem(MOCK_KEY, on ? "1" : "0");
    } catch {
      /* not remembered; fine */
    }
  };

  return (
    <div className="home">
      {import.meta.env.DEV && (
        <label className="dev-toggle">
          <input type="checkbox" checked={mock} onChange={(e) => toggleMock(e.target.checked)} />
          Mock activity data
          <span className="hint">dev builds only · a year of generated sessions for your games</span>
        </label>
      )}
      <ContinuePlaying games={games} running={running} onOpen={onOpen} onLaunch={onLaunch} />
      <OnlineFriends games={games} onOpen={onOpen} />
      <div className="home-pair">
        <ThisWeek games={games} running={running} onOpen={onOpen} load={load} />
        <NewInLibrary games={games} onOpen={onOpen} />
      </div>
      <LibraryStats games={games} onLibrary={onLibrary} />
      <div className="home-pair">
        <MostPlayed games={games} onOpen={onOpen} />
        <AlmostDone games={games} onOpen={onOpen} />
      </div>
      <Activity games={games} running={running} onOpen={onOpen} load={load} />
    </div>
  );
}

/** A game's small square icon in Home's lists (a blank square for a removed game). */
function SmallIcon({ game }: { game: Game | undefined }) {
  return game ? <GameIcon game={game} size={28} /> : <Cover path={null} title="?" />;
}

// ---------- continue playing ----------

/** The narrowest a Continue playing card gets, and the space between cards (as in the CSS). */
const RECENT_MIN_WIDTH = 136;
const RECENT_GAP = 16;
const RECENT_MAX = 12;

/** How many cards of at least `minWidth` fit side by side in the element (kept up to date on resize). */
function useFittingCount(minWidth: number, gap: number): [React.RefCallback<HTMLElement>, number] {
  const [count, setCount] = useState(RECENT_MAX);
  const observer = useRef<ResizeObserver | null>(null);
  const ref = useCallback(
    (el: HTMLElement | null) => {
      observer.current?.disconnect();
      if (!el) return;
      const measure = () => setCount(Math.max(1, Math.min(RECENT_MAX, Math.floor((el.clientWidth + gap) / (minWidth + gap)))));
      observer.current = new ResizeObserver(measure);
      observer.current.observe(el);
      measure();
    },
    [minWidth, gap],
  );
  return [ref, count];
}

function ContinuePlaying({ games, running, onOpen, onLaunch }: Omit<Props, "onLibrary">) {
  const recent = useMemo(
    () =>
      games
        .filter((g) => running.has(g.id) || g.lastPlayed)
        .sort((a, b) => Number(running.has(b.id)) - Number(running.has(a.id)) || (b.lastPlayed ?? 0) - (a.lastPlayed ?? 0))
        .slice(0, 12),
    [games, running],
  );
  const [row, fits] = useFittingCount(RECENT_MIN_WIDTH, RECENT_GAP);
  if (recent.length === 0) return null;
  const shown = recent.slice(0, fits);
  return (
    <section className="home-section">
      <h2 className="home-title">Continue playing</h2>
      <div className="recent-row" ref={row} style={{ gridTemplateColumns: `repeat(${fits}, minmax(0, 1fr))` }}>
        {shown.map((g) => {
          const playing = running.has(g.id);
          return (
            <div
              key={g.id}
              className={`tile recent${playing ? " running" : ""}`}
              role="button"
              tabIndex={0}
              aria-label={g.title}
              onClick={() => onOpen(g)}
              onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && (e.preventDefault(), onOpen(g))}
            >
              <div className="poster">
                <Cover path={g.coverPath} title={g.title} />
                <div className="shade" />
                {!playing && g.installed && (
                  <button
                    className="tile-play"
                    tabIndex={-1}
                    title="Play"
                    aria-label={`Play ${g.title}`}
                    onClick={(e) => {
                      e.stopPropagation();
                      onLaunch(g);
                    }}
                  >
                    <Icon name="play" size={22} />
                  </button>
                )}
              </div>
              <div className="tile-title">{g.title}</div>
              <div className="tile-meta">{playing ? "Playing now" : formatLastPlayed(g.lastPlayed)}</div>
            </div>
          );
        })}
      </div>
    </section>
  );
}

// ---------- library at a glance ----------

function LibraryStats({ games, onLibrary }: { games: Game[]; onLibrary: (t: LibraryTarget) => void }) {
  const s = useMemo(() => {
    const minutes = games.reduce((sum, g) => sum + g.playtimeMinutes, 0);
    const installed = games.filter((g) => g.installed).length;
    const never = games.filter((g) => g.playtimeMinutes <= 0 && !g.lastPlayed).length;
    const withAch = games.filter((g) => g.achievements && g.achievements.total > 0);
    const unlocked = withAch.reduce((sum, g) => sum + g.achievements!.unlocked, 0);
    const perfect = withAch.filter((g) => g.achievements!.unlocked >= g.achievements!.total).length;
    return { minutes, installed, never, unlocked, perfect, withAch: withAch.length };
  }, [games]);
  const pct = games.length ? Math.round((100 * s.never) / games.length) : 0;
  return (
    <section className="home-section">
      <h2 className="home-title">Your library</h2>
      <div className="detail-stats">
        <Tile
          label="Total playtime"
          value={formatHours(s.minutes * 60)}
          sub="all stores together"
          onClick={s.minutes > 0 ? () => onLibrary("most-played") : undefined}
          hint="Your library, most played first"
        />
        <Tile
          label="Games"
          value={games.length.toLocaleString()}
          sub={`${s.installed} installed`}
          onClick={games.length > 0 ? () => onLibrary("all") : undefined}
          hint="All your games"
        />
        <Tile
          label="Never played"
          value={s.never.toLocaleString()}
          sub={`${pct}% of your library`}
          onClick={s.never > 0 ? () => onLibrary("never-played") : undefined}
          hint="The games you haven't played yet"
        />
        {s.withAch > 0 && (
          <Tile
            label="Achievements"
            value={s.unlocked.toLocaleString()}
            sub={`${s.perfect} ${s.perfect === 1 ? "game" : "games"} at 100%`}
            onClick={() => onLibrary("achievements")}
            hint="Your games with achievements, closest to 100% first"
          />
        )}
        <button className="stat library-cta" onClick={() => onLibrary("all")}>
          <span className="library-cta-text">
            <span className="library-cta-title">View library</span>
            <span className="library-cta-sub">All {games.length.toLocaleString()} games</span>
          </span>
          <Icon name="arrow" size={22} />
        </button>
      </div>
    </section>
  );
}

/** A stat tile; with `onClick` it's a button that opens what the number is about. */
function Tile({ label, value, sub, onClick, hint }: { label: string; value: string; sub?: string; onClick?: () => void; hint?: string }) {
  const body = (
    <>
      <div className="stat-label">
        {label}
        {onClick && <Icon name="arrow" size={12} />}
      </div>
      <div className="stat-value">{value}</div>
      {sub && <div className="stat-sub">{sub}</div>}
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

// ---------- ranked bars ----------

interface Bar {
  key: string | number;
  label: string;
  value: number;
  /** What's printed at the bar's end. */
  display: string;
  icon?: React.ReactNode;
  onClick?: () => void;
}

/** Ranked horizontal bars, largest first, one hue; the value sits at each bar's end. */
function RankedBars({ bars, empty }: { bars: Bar[]; empty: string }) {
  if (bars.length === 0) return <p className="muted small home-empty">{empty}</p>;
  const max = Math.max(...bars.map((b) => b.value), 1);
  return (
    <div className="ranked">
      {bars.map((b) => {
        const Row = b.onClick ? "button" : "div";
        return (
          <Row key={b.key} className="ranked-row" onClick={b.onClick}>
            <span className="ranked-label">
              {b.icon}
              <span>{b.label}</span>
            </span>
            <span className="ranked-track">
              {/* Room is left after the longest bar for its value. */}
              <span className="ranked-bar" style={{ width: `max(3px, calc((100% - 76px) * ${b.value / max}))` }} />
              <span className="ranked-value">{b.display}</span>
            </span>
          </Row>
        );
      })}
    </div>
  );
}

function MostPlayed({ games, onOpen }: { games: Game[]; onOpen: (g: Game) => void }) {
  const bars = useMemo(
    () =>
      games
        .filter((g) => g.playtimeMinutes > 0)
        .sort((a, b) => b.playtimeMinutes - a.playtimeMinutes)
        .slice(0, 8)
        .map((g) => ({ key: g.id, label: g.title, value: g.playtimeMinutes, display: formatPlaytime(g.playtimeMinutes), onClick: () => onOpen(g) })),
    [games, onOpen],
  );
  return (
    <section className="card home-card">
      <h2 className="home-card-title">Most played</h2>
      <p className="muted small">All time, every store together</p>
      <RankedBars bars={bars} empty="Nothing played yet." />
    </section>
  );
}

// ---------- activity ----------

type Period = "7d" | "30d" | "90d" | "12m";
const PERIODS: { key: Period; label: string }[] = [
  { key: "7d", label: "7 days" },
  { key: "30d", label: "30 days" },
  { key: "90d", label: "90 days" },
  { key: "12m", label: "12 months" },
];

interface Bucket {
  start: Date;
  end: Date;
  /** Axis label (may be empty to thin out labels). */
  tick: string;
  /** Full name for the tooltip. */
  name: string;
  seconds: number;
  /** Seconds per game in this bucket. */
  perGame: Map<number, number>;
}

/** The period split into days, weeks (from Monday) or months, in your local time. */
function buckets(period: Period): Bucket[] {
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  const out: Bucket[] = [];
  const make = (start: Date, end: Date, tick: string, name: string) =>
    out.push({ start, end, tick, name, seconds: 0, perGame: new Map() });
  const day = (d: Date, n: number) => new Date(d.getFullYear(), d.getMonth(), d.getDate() + n);
  const short = (d: Date) => d.toLocaleDateString(undefined, { day: "numeric", month: "short" });

  if (period === "7d" || period === "30d") {
    const n = period === "7d" ? 7 : 30;
    for (let i = n - 1; i >= 0; i--) {
      const start = day(today, -i);
      const tick =
        period === "7d" ? start.toLocaleDateString(undefined, { weekday: "short" }) : i % 5 === 0 ? short(start) : "";
      make(start, day(start, 1), tick, start.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" }));
    }
  } else if (period === "90d") {
    const monday = day(today, -((today.getDay() + 6) % 7));
    for (let i = 12; i >= 0; i--) {
      const start = day(monday, -7 * i);
      make(start, day(start, 7), i % 2 === 0 ? short(start) : "", `Week of ${short(start)}`);
    }
  } else {
    for (let i = 11; i >= 0; i--) {
      const start = new Date(today.getFullYear(), today.getMonth() - i, 1);
      const end = new Date(start.getFullYear(), start.getMonth() + 1, 1);
      make(start, end, start.toLocaleDateString(undefined, { month: "short" }), start.toLocaleDateString(undefined, { month: "long", year: "numeric" }));
    }
  }
  return out;
}

function Activity({
  games,
  running,
  onOpen,
  load: loadActivity,
}: {
  games: Game[];
  running: Map<number, number>;
  onOpen: (g: Game) => void;
  load: LoadActivity;
}) {
  const [period, setPeriod] = useState<Period>("30d");
  const [data, setData] = useState<ActivityData | null>(null);
  const [loading, setLoading] = useState(true);
  const runningKey = [...running.keys()].join(",");

  const frame = useMemo(() => buckets(period), [period]);
  const since = Math.floor(frame[0].start.getTime() / 1000);

  useEffect(() => {
    let live = true;
    setLoading(true);
    const load = () =>
      loadActivity(since)
        .then((d) => live && setData(d))
        .catch(() => {})
        .finally(() => live && setLoading(false));
    load();
    // While a game runs its session grows; refresh now and then so the chart keeps up.
    const timer = runningKey ? setInterval(load, 60_000) : undefined;
    return () => {
      live = false;
      if (timer) clearInterval(timer);
    };
  }, [since, runningKey, loadActivity]);

  const byId = useMemo(() => new Map(games.map((g) => [g.id, g])), [games]);

  // Sessions split over the buckets they overlap (a session past midnight counts for both days).
  const stats = useMemo(() => {
    const filled = frame.map((b) => ({ ...b, seconds: 0, perGame: new Map<number, number>() }));
    const perGame = new Map<number, number>();
    let sessions = 0;
    let longest: { seconds: number; gameId: number } | null = null;
    // Seconds per weekday (Monday first) and hour of the day.
    const heat = Array.from({ length: 7 }, () => new Array<number>(24).fill(0));
    for (const s of data?.sessions ?? []) {
      const start = Math.max(s.startedAt, since);
      if (s.endedAt <= start) continue;
      for (let t = start; t < s.endedAt; ) {
        const d = new Date(t * 1000);
        const nextHour = new Date(d.getFullYear(), d.getMonth(), d.getDate(), d.getHours() + 1).getTime() / 1000;
        const to = Math.min(s.endedAt, nextHour);
        heat[(d.getDay() + 6) % 7][d.getHours()] += to - t;
        t = to;
      }
      sessions++;
      const length = s.endedAt - s.startedAt;
      if (!longest || length > longest.seconds) longest = { seconds: length, gameId: s.gameId };
      for (const b of filled) {
        const from = Math.max(start, b.start.getTime() / 1000);
        const to = Math.min(s.endedAt, b.end.getTime() / 1000);
        if (to <= from) continue;
        b.seconds += to - from;
        b.perGame.set(s.gameId, (b.perGame.get(s.gameId) ?? 0) + to - from);
        perGame.set(s.gameId, (perGame.get(s.gameId) ?? 0) + to - from);
      }
    }
    const total = filled.reduce((sum, b) => sum + b.seconds, 0);
    return { filled, perGame, sessions, longest, total, heat };
  }, [data, frame, since]);

  const top: Bar[] = [...stats.perGame.entries()]
    .sort((a, b) => b[1] - a[1])
    .slice(0, 6)
    .flatMap(([id, seconds]) => {
      const g = byId.get(id);
      return g ? [{ key: id, label: g.title, value: seconds, display: formatHours(seconds), onClick: () => onOpen(g) }] : [];
    });

  const trackingSince = data?.trackingSince ?? null;
  const longestGame = stats.longest ? byId.get(stats.longest.gameId) : undefined;

  return (
    <section className="home-section">
      <div className="home-filter-row">
        <h2 className="home-title">Your activity</h2>
        <div className="segmented" role="group" aria-label="Period">
          {PERIODS.map((p) => (
            <button key={p.key} className={period === p.key ? "on" : ""} onClick={() => setPeriod(p.key)}>
              {p.label}
            </button>
          ))}
        </div>
      </div>
      <p className="muted small home-note">
        {trackingSince
          ? `From the sessions Shelf tracks itself, since ${new Date(trackingSince * 1000).toLocaleDateString(undefined, { day: "numeric", month: "long", year: "numeric" })}.`
          : "From the sessions Shelf tracks itself. Play something and it shows up here."}
      </p>

      <div className={`home-activity${loading && data ? " refreshing" : ""}`}>
        <div className="detail-stats">
          <Tile label="Played" value={stats.total ? formatHours(stats.total) : "0 h"} />
          <Tile label="Sessions" value={stats.sessions.toLocaleString()} />
          <Tile label="Games played" value={stats.perGame.size.toLocaleString()} />
          <Tile
            label="Longest session"
            value={stats.longest ? formatHours(stats.longest.seconds) : "–"}
            sub={longestGame?.title}
          />
        </div>
        <section className="card home-card">
          <h2 className="home-card-title">Time played</h2>
          <p className="muted small">
            Per {period === "90d" ? "week" : period === "12m" ? "month" : "day"} · click a column for its sessions
          </p>
          <ActivityChart key={period} buckets={stats.filled} byId={byId} sessions={data?.sessions ?? []} onOpen={onOpen} />
        </section>
        <div className="home-pair wide-left">
          <section className="card home-card">
            <h2 className="home-card-title">When you play</h2>
            <p className="muted small">Time played per weekday and hour of the day · click a cell for its sessions</p>
            <Heatmap key={period} heat={stats.heat} byId={byId} sessions={(data?.sessions ?? []).filter((s) => s.endedAt > since)} since={since} onOpen={onOpen} />
          </section>
          <section className="card home-card">
            <h2 className="home-card-title">Most played in this period</h2>
            <p className="muted small">{PERIODS.find((p) => p.key === period)!.label}</p>
            <RankedBars bars={top} empty="Nothing played in this period." />
          </section>
        </div>
      </div>
    </section>
  );
}

// ---------- hover tooltip ----------

interface TipRow {
  key: string | number;
  /** The series color, shown as a short line key. */
  color: string;
  label: string;
  value: string;
}

/** What a hovered mark shows: the value first, then what it is, then a row per game. */
interface TipData {
  /** The hovered mark, in window coordinates: the tooltip sits just above it. */
  anchor: DOMRect;
  value: string;
  title: string;
  rows?: TipRow[];
  /** Games not listed ("and 2 more"). */
  more?: number;
}

/**
 * One floating tooltip for every chart: above the hovered mark, flipped below when there's no
 * room, kept inside the window. It disappears when the page scrolls.
 */
function HoverTip({ tip, onClear }: { tip: TipData | null; onClear: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!tip || !el) return setPos(null);
    const w = el.offsetWidth;
    const h = el.offsetHeight;
    const left = Math.max(8, Math.min(tip.anchor.left + tip.anchor.width / 2 - w / 2, window.innerWidth - w - 8));
    const above = tip.anchor.top - h - 10;
    setPos({ left, top: above >= 8 ? above : tip.anchor.bottom + 10 });
  }, [tip]);

  useEffect(() => {
    if (!tip) return;
    window.addEventListener("scroll", onClear, true);
    return () => window.removeEventListener("scroll", onClear, true);
  }, [tip, onClear]);

  if (!tip) return null;
  return (
    <div ref={ref} className="hover-tip" role="tooltip" style={pos ? { left: pos.left, top: pos.top } : { left: -9999, top: 0 }}>
      <strong>{tip.value}</strong>
      <span className="hover-tip-title">{tip.title}</span>
      {tip.rows && tip.rows.length > 0 && (
        <span className="hover-tip-rows">
          {tip.rows.map((r) => (
            <span key={r.key} className="hover-tip-row">
              <span className="hover-tip-key" style={{ background: r.color }} />
              <span className="hover-tip-name">{r.label}</span>
              <span className="hover-tip-value">{r.value}</span>
            </span>
          ))}
          {!!tip.more && (
            <span className="hover-tip-more">
              and {tip.more} more {tip.more === 1 ? "game" : "games"}
            </span>
          )}
        </span>
      )}
    </div>
  );
}

/** The bar inside a hovered slot, or a thin strip at the slot's baseline when it has none. */
function anchorOf(slot: HTMLElement, barSelector: string): DOMRect {
  const bar = slot.querySelector(barSelector);
  if (bar) return bar.getBoundingClientRect();
  const r = slot.getBoundingClientRect();
  return new DOMRect(r.left, r.bottom - 2, r.width, 2);
}

/** Tooltip rows for a bucket's games, most time first: the top few, plus how many more. */
function gameRows(perGame: Map<number, number>, byId: Map<number, Game>, colorOf: (id: number) => string, limit = 8) {
  const sorted = [...perGame.entries()].sort((a, b) => b[1] - a[1]);
  return {
    rows: sorted.slice(0, limit).map(([id, s]) => ({
      key: id,
      color: colorOf(id),
      label: byId.get(id)?.title ?? "Removed game",
      value: formatHours(s),
    })),
    more: Math.max(0, sorted.length - limit),
  };
}

// ---------- activity columns ----------

function ActivityChart({
  buckets,
  byId,
  sessions,
  onOpen,
}: {
  buckets: Bucket[];
  byId: Map<number, Game>;
  sessions: PlayedSession[];
  onOpen: (g: Game) => void;
}) {
  const [hover, setHover] = useState<number | null>(null);
  /** The column whose sessions are listed below the chart. */
  const [selected, setSelected] = useState<number | null>(null);
  const [tip, setTip] = useState<TipData | null>(null);
  const maxSeconds = Math.max(...buckets.map((b) => b.seconds), 0);
  const ticks = niceTicks(maxSeconds / 3600);
  const top = ticks[ticks.length - 1] * 3600 || 1;

  const show = (i: number, slot: HTMLElement) => {
    const b = buckets[i];
    setHover(i);
    setTip({
      anchor: anchorOf(slot, ".chart-col"),
      value: b.seconds ? formatHours(b.seconds) : "Nothing played",
      title: b.name,
      ...gameRows(b.perGame, byId, () => "var(--accent)"),
    });
  };
  const hide = useCallback(() => {
    setHover(null);
    setTip(null);
  }, []);

  return (
    <div className="chart">
      <div className="chart-plot">
        {ticks.map((t) => (
          <div key={t} className="chart-grid" style={{ bottom: `${(100 * t * 3600) / top}%` }}>
            <span>{t === 0 ? "0" : `${t} h`}</span>
          </div>
        ))}
        <div className={`chart-columns${hover != null ? " has-hover" : ""}`} onPointerLeave={hide}>
          {buckets.map((b, i) => (
            <div
              key={b.start.getTime()}
              className={`chart-slot${hover === i ? " hover" : ""}${selected === i ? " selected" : ""}${b.seconds > 0 ? "" : " no-play"}`}
              onClick={() => b.seconds > 0 && setSelected(selected === i ? null : i)}
              onKeyDown={(e) => b.seconds > 0 && (e.key === "Enter" || e.key === " ") && (e.preventDefault(), setSelected(selected === i ? null : i))}
              tabIndex={b.seconds > 0 ? 0 : -1}
              aria-label={`${b.name}: ${b.seconds ? formatHours(b.seconds) : "nothing played"}`}
              onPointerEnter={(e) => (b.seconds > 0 ? show(i, e.currentTarget) : hide())}
              onFocus={(e) => (b.seconds > 0 ? show(i, e.currentTarget) : hide())}
              onBlur={hide}
            >
              {b.seconds > 0 && <span className="chart-col" style={{ height: `${Math.max(1.5, (100 * b.seconds) / top)}%` }} />}
            </div>
          ))}
        </div>
      </div>
      <div className="chart-ticks">
        {buckets.map((b) => (
          <span key={b.start.getTime()}>{b.tick}</span>
        ))}
      </div>
      <HoverTip tip={tip} onClear={hide} />
      {selected != null && (
        <SessionList
          title={buckets[selected].name}
          sessions={sessions.filter(
            (s) => s.endedAt > buckets[selected].start.getTime() / 1000 && s.startedAt < buckets[selected].end.getTime() / 1000,
          )}
          byId={byId}
          onOpen={onOpen}
          onClose={() => setSelected(null)}
        />
      )}
    </div>
  );
}

/**
 * The sessions behind a clicked column or cell, newest first: cover, game (opens its page), when,
 * and how long.
 */
function SessionList({
  title,
  sessions,
  byId,
  onOpen,
  onClose,
}: {
  title: string;
  sessions: PlayedSession[];
  byId: Map<number, Game>;
  onOpen: (g: Game) => void;
  onClose: () => void;
}) {
  const list = [...sessions].sort((a, b) => b.startedAt - a.startedAt);
  const shown = list.slice(0, 50);
  const time = (t: number) => new Date(t * 1000).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  const day = (t: number) => new Date(t * 1000).toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short" });
  return (
    <div className="session-list">
      <div className="session-list-head">
        <strong>{title}</strong>
        <span className="muted small">
          {list.length} {list.length === 1 ? "session" : "sessions"}
        </span>
        <button className="icon-btn" title="Close" onClick={onClose}>
          <Icon name="close" size={13} />
        </button>
      </div>
      {list.length === 0 ? (
        <p className="muted small">Nothing played here.</p>
      ) : (
        <div className="session-rows">
          {shown.map((s) => {
            const g = byId.get(s.gameId);
            return (
              <button key={`${s.gameId}-${s.startedAt}`} className="session-row" onClick={() => g && onOpen(g)} disabled={!g}>
                <span className="new-cover">
                  <SmallIcon game={g} />
                </span>
                <span className="session-row-game">{g?.title ?? "Removed game"}</span>
                <span className="session-row-when">
                  {day(s.startedAt)} · {time(s.startedAt)}–{time(s.endedAt)}
                </span>
                <span className="session-row-length">{formatHours(s.endedAt - s.startedAt)}</span>
              </button>
            );
          })}
          {list.length > shown.length && <p className="muted small">And {list.length - shown.length} more.</p>}
        </div>
      )}
    </div>
  );
}

/** 0 plus up to 4 round hour marks covering `max` hours. */
function niceTicks(max: number): number[] {
  if (max <= 0) return [0, 1];
  const steps = [0.5, 1, 2, 3, 5, 10, 20, 25, 50, 100, 200, 500];
  const step = steps.find((s) => max / s <= 4) ?? Math.ceil(max / 4);
  const out = [0];
  while (out[out.length - 1] < max) out.push(out[out.length - 1] + step);
  return out;
}

// ---------- when you play ----------

const WEEKDAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
/** Opacity steps of the accent for the heatmap: more time, more ink (one hue, faint to strong). */
const HEAT_STEPS = [0.22, 0.42, 0.62, 0.82, 1];

/** Weekday × hour grid; each cell's ink steps up with the time played in that hour. */
function Heatmap({
  heat,
  byId,
  sessions,
  since,
  onOpen,
}: {
  heat: number[][];
  byId: Map<number, Game>;
  sessions: PlayedSession[];
  since: number;
  onOpen: (g: Game) => void;
}) {
  const [hover, setHover] = useState<{ day: number; hour: number } | null>(null);
  const [selected, setSelected] = useState<{ day: number; hour: number } | null>(null);
  /** Sessions that were going at some point during the selected weekday and hour. */
  const inSlot = (slot: { day: number; hour: number }) =>
    sessions.filter((s) => {
      for (let t = Math.max(s.startedAt, since); t < s.endedAt; ) {
        const d = new Date(t * 1000);
        if ((d.getDay() + 6) % 7 === slot.day && d.getHours() === slot.hour) return true;
        t = new Date(d.getFullYear(), d.getMonth(), d.getDate(), d.getHours() + 1).getTime() / 1000;
      }
      return false;
    });
  const [tip, setTip] = useState<TipData | null>(null);
  const hide = useCallback(() => {
    setHover(null);
    setTip(null);
  }, []);
  const max = Math.max(...heat.flat(), 0);
  const step = (seconds: number) =>
    seconds <= 0 || max <= 0 ? -1 : Math.min(HEAT_STEPS.length - 1, Math.floor((seconds / max) * HEAT_STEPS.length));
  const hourName = (h: number) => `${String(h).padStart(2, "0")}:00–${String((h + 1) % 24).padStart(2, "0")}:00`;
  return (
    <div className="heatmap">
      <div className={`heat-grid${hover ? " has-hover" : ""}`} onPointerLeave={hide}>
        {heat.map((row, day) => (
          <div key={day} className="heat-row">
            <span className="heat-day">{WEEKDAYS[day].slice(0, 3)}</span>
            {row.map((seconds, hour) => {
              const i = step(seconds);
              return (
                <span
                  key={hour}
                  className={`heat-cell${hover?.day === day && hover.hour === hour ? " hover" : ""}${selected?.day === day && selected.hour === hour ? " selected" : ""}${seconds > 0 ? "" : " no-play"}`}
                  onClick={() => seconds > 0 && setSelected(selected?.day === day && selected.hour === hour ? null : { day, hour })}
                  style={i >= 0 ? { background: `rgb(139 108 255 / ${HEAT_STEPS[i]})` } : undefined}
                  aria-label={`${WEEKDAYS[day]}, ${hourName(hour)}: ${seconds ? formatHours(seconds) : "nothing"}`}
                  onPointerEnter={(e) => {
                    // Nothing played here: nothing to show.
                    if (seconds <= 0) return hide();
                    setHover({ day, hour });
                    setTip({
                      anchor: e.currentTarget.getBoundingClientRect(),
                      value: seconds ? formatHours(seconds) : "Nothing played",
                      title: `${WEEKDAYS[day]}s, ${hourName(hour)}`,
                    });
                  }}
                />
              );
            })}
          </div>
        ))}
        <div className="heat-row heat-hours">
          <span className="heat-day" />
          {Array.from({ length: 24 }, (_, h) => (
            <span key={h}>{h % 6 === 0 ? String(h).padStart(2, "0") : ""}</span>
          ))}
        </div>
      </div>
      <div className="heat-foot">
        <span className="muted small">{max > 0 ? "Total time per hour slot over the period" : "Nothing played in this period"}</span>
        <span className="heat-legend" aria-hidden>
          Less
          {HEAT_STEPS.map((o) => (
            <span key={o} style={{ background: `rgb(139 108 255 / ${o})` }} />
          ))}
          More
        </span>
      </div>
      <HoverTip tip={tip} onClear={hide} />
      {selected && (
        <SessionList
          title={`${WEEKDAYS[selected.day]}s, ${hourName(selected.hour)}`}
          sessions={inSlot(selected)}
          byId={byId}
          onOpen={onOpen}
          onClose={() => setSelected(null)}
        />
      )}
    </div>
  );
}

// ---------- this week ----------

/** Monday 00:00 of the week `weeksAgo` weeks back, in your local time. */
function weekStart(weeksAgo: number): Date {
  const d = new Date();
  d.setHours(0, 0, 0, 0);
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() - ((d.getDay() + 6) % 7) - 7 * weeksAgo);
}

/** Seconds played per local day and game, keyed by midnight (ms). Sessions past midnight count for both days. */
function secondsPerDay(sessions: ActivityData["sessions"], since: number): Map<number, Map<number, number>> {
  const out = new Map<number, Map<number, number>>();
  for (const s of sessions) {
    for (let t = Math.max(s.startedAt, since); t < s.endedAt; ) {
      const d = new Date(t * 1000);
      const midnight = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
      const next = new Date(d.getFullYear(), d.getMonth(), d.getDate() + 1).getTime() / 1000;
      const to = Math.min(s.endedAt, next);
      const day = out.get(midnight) ?? new Map<number, number>();
      day.set(s.gameId, (day.get(s.gameId) ?? 0) + to - t);
      out.set(midnight, day);
      t = to;
    }
  }
  return out;
}

const sum = (m: Map<number, number> | undefined) => (m ? [...m.values()].reduce((a, b) => a + b, 0) : 0);

/**
 * Colors for the week's games: the four with the most time this week, in this fixed order (checked
 * for color-blind separation on the card surface); everything else is "Other".
 */
const WEEK_COLORS = ["#338ced", "#e76624", "#00a888", "#d28e05"];
const OTHER_COLOR = "#5f6675";

/**
 * This week against last week, days played and your streak; a bar per day split by game, and the
 * games you played this week (cover, color, time).
 */
function ThisWeek({
  games,
  running,
  onOpen,
  load: loadActivity,
}: {
  games: Game[];
  running: Map<number, number>;
  onOpen: (g: Game) => void;
  load: LoadActivity;
}) {
  const [data, setData] = useState<ActivityData | null>(null);
  const [hoverDay, setHoverDay] = useState<number | null>(null);
  const [tip, setTip] = useState<TipData | null>(null);
  const hideTip = useCallback(() => {
    setHoverDay(null);
    setTip(null);
  }, []);
  const runningKey = [...running.keys()].join(",");
  // Enough history for a long streak (from midnight, so it's stable through the day).
  const since = useMemo(() => {
    const d = new Date();
    d.setHours(0, 0, 0, 0);
    return Math.floor(d.getTime() / 1000) - 120 * 86400;
  }, []);

  useEffect(() => {
    let live = true;
    const load = () =>
      loadActivity(since)
        .then((d) => live && setData(d))
        .catch(() => {});
    load();
    const timer = runningKey ? setInterval(load, 60_000) : undefined;
    return () => {
      live = false;
      if (timer) clearInterval(timer);
    };
  }, [since, runningKey, loadActivity]);

  const byId = useMemo(() => new Map(games.map((g) => [g.id, g])), [games]);

  const w = useMemo(() => {
    const days = secondsPerDay(data?.sessions ?? [], since);
    const thisStart = weekStart(0);
    const lastStart = weekStart(1);
    const dayAt = (start: Date, i: number) => new Date(start.getFullYear(), start.getMonth(), start.getDate() + i);
    const week = Array.from({ length: 7 }, (_, i) => {
      const date = dayAt(thisStart, i);
      const perGame = days.get(date.getTime()) ?? new Map<number, number>();
      return { date, perGame, seconds: sum(perGame) };
    });
    let last = 0;
    for (let i = 0; i < 7; i++) last += sum(days.get(dayAt(lastStart, i).getTime()));

    // The week's games, most time first; the top four get a color each.
    const perGame = new Map<number, number>();
    for (const d of week) for (const [id, s] of d.perGame) perGame.set(id, (perGame.get(id) ?? 0) + s);
    const ranked = [...perGame.entries()].sort((a, b) => b[1] - a[1]);
    const colorOf = new Map(ranked.slice(0, WEEK_COLORS.length).map(([id], i) => [id, WEEK_COLORS[i]]));

    // Days in a row up to today; not having played yet today doesn't break it.
    const today = new Date();
    today.setHours(0, 0, 0, 0);
    let streak = 0;
    for (let i = sum(days.get(today.getTime())) > 0 ? 0 : 1; i < 400; i++) {
      if (sum(days.get(dayAt(today, -i).getTime())) <= 0) break;
      streak++;
    }
    const total = week.reduce((s, d) => s + d.seconds, 0);
    return { week, total, last, streak, ranked, colorOf, daysPlayed: week.filter((d) => d.seconds > 0).length };
  }, [data, since]);

  const diff = w.total - w.last;
  const compare =
    w.last === 0 && w.total === 0
      ? "Nothing played last week either"
      : Math.abs(diff) < 60
        ? "About the same as last week"
        : `${formatHours(Math.abs(diff))} ${diff > 0 ? "more" : "less"} than last week`;
  const max = Math.max(...w.week.map((d) => d.seconds), 1);
  const todayIndex = (new Date().getDay() + 6) % 7;
  const colorFor = (id: number) => w.colorOf.get(id) ?? OTHER_COLOR;

  // Segments per day: the colored games in their fixed order, then everything else as one "Other".
  const segments = (perGame: Map<number, number>) => {
    const out: { key: string; color: string; seconds: number }[] = [];
    let other = 0;
    for (const [id, s] of [...perGame.entries()].sort((a, b) => (w.colorOf.has(a[0]) ? WEEK_COLORS.indexOf(colorFor(a[0])) : 99) - (w.colorOf.has(b[0]) ? WEEK_COLORS.indexOf(colorFor(b[0])) : 99))) {
      if (w.colorOf.has(id)) out.push({ key: String(id), color: colorFor(id), seconds: s });
      else other += s;
    }
    if (other > 0) out.push({ key: "other", color: OTHER_COLOR, seconds: other });
    return out;
  };
  const showDay = (i: number, slot: HTMLElement) => {
    const d = w.week[i];
    setHoverDay(i);
    setTip({
      anchor: anchorOf(slot, ".week-stack"),
      value: i > todayIndex ? "Still to come" : d.seconds ? formatHours(d.seconds) : "Nothing played",
      title: d.date.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" }),
      ...gameRows(d.perGame, byId, colorFor),
    });
  };

  const shown = w.ranked.slice(0, 5);
  const more = w.ranked.length - shown.length;
  const showRest = (el: HTMLElement) =>
    setTip({
      anchor: el.getBoundingClientRect(),
      value: `${more} more ${more === 1 ? "game" : "games"}`,
      title: "Also played this week",
      rows: w.ranked.slice(5).map(([id, seconds]) => ({
        key: id,
        color: colorFor(id),
        label: byId.get(id)?.title ?? "Removed game",
        value: formatHours(seconds),
      })),
    });

  return (
    <section className="card home-card week-card">
      <h2 className="home-card-title">This week</h2>
      <div className="week-figures">
        <div className="week-total">{w.total ? formatHours(w.total) : "0 h"}</div>
        <div className="muted small">{compare}</div>
        <div className="week-facts">
          <span>
            <strong>{w.daysPlayed}</strong> of 7 days played
          </span>
          <span>
            <strong>{w.streak}</strong> {w.streak === 1 ? "day" : "days"} in a row
          </span>
        </div>
      </div>
      <div className="week-body">
        <div
          className={`week-bars${hoverDay != null ? " has-hover" : ""}`}
          aria-label="Time played per day this week, split by game"
          onPointerLeave={hideTip}
        >
          {w.week.map((d, i) => (
            <div
              key={i}
              className={`week-day${i === todayIndex ? " today" : ""}${i > todayIndex ? " future" : ""}${hoverDay === i ? " hover" : ""}`}
              tabIndex={d.seconds > 0 ? 0 : -1}
              aria-label={`${d.date.toLocaleDateString(undefined, { weekday: "long" })}: ${d.seconds ? formatHours(d.seconds) : "nothing played"}`}
              onPointerEnter={(e) => (d.seconds > 0 ? showDay(i, e.currentTarget) : hideTip())}
              onFocus={(e) => (d.seconds > 0 ? showDay(i, e.currentTarget) : hideTip())}
              onBlur={hideTip}
            >
              <span className="week-bar-slot">
                {d.seconds > 0 && (
                  <span className="week-stack" style={{ height: `${Math.max(6, (100 * d.seconds) / max)}%` }}>
                    {segments(d.perGame).map((seg) => (
                      <span key={seg.key} style={{ flexGrow: seg.seconds, background: seg.color }} />
                    ))}
                  </span>
                )}
              </span>
              <span className="week-label">{d.date.toLocaleDateString(undefined, { weekday: "narrow" })}</span>
            </div>
          ))}
        </div>
        <HoverTip tip={tip} onClear={hideTip} />
        <div className="week-games">
          {shown.length === 0 && <p className="muted small">No games played yet this week.</p>}
          {shown.map(([id, seconds]) => {
            const g = byId.get(id);
            return (
              <button key={id} className="week-game" onClick={() => g && onOpen(g)} disabled={!g}>
                <span className="week-key" style={{ background: colorFor(id) }} />
                <span className="week-icon">
                  <SmallIcon game={g} />
                </span>
                <span className="week-game-name">{g?.title ?? "Removed game"}</span>
                <span className="week-game-time">{formatHours(seconds)}</span>
              </button>
            );
          })}
          {more > 0 && (
            // Hover (or focus) for the games that don't fit in the list.
            <span
              className="muted small week-more"
              tabIndex={0}
              onPointerEnter={(e) => showRest(e.currentTarget)}
              onFocus={(e) => showRest(e.currentTarget)}
              onPointerLeave={hideTip}
              onBlur={hideTip}
            >
              and {more} more {more === 1 ? "game" : "games"}
            </span>
          )}
        </div>
      </div>
    </section>
  );
}

// ---------- new in your library ----------

/**
 * Games that appeared in the last 30 days, newest first. The first big import (everything Shelf
 * found when you set it up) doesn't count as new.
 */
function NewInLibrary({ games, onOpen }: { games: Game[]; onOpen: (g: Game) => void }) {
  const list = useMemo(() => {
    if (games.length === 0) return [];
    const firstImport = Math.min(...games.map((g) => g.addedAt));
    const cutoff = Math.max(firstImport + 3600, Date.now() / 1000 - 30 * 86400);
    return games
      .filter((g) => g.addedAt > cutoff)
      .sort((a, b) => b.addedAt - a.addedAt)
      .slice(0, 6);
  }, [games]);

  return (
    <section className="card home-card">
      <h2 className="home-card-title">New in your library</h2>
      <p className="muted small">Added in the last 30 days</p>
      {list.length === 0 ? (
        <p className="muted small home-empty">Nothing new lately. New purchases and free games show up here after a sync.</p>
      ) : (
        <div className="new-list">
          {list.map((g) => (
            <button key={g.id} className="new-row" onClick={() => onOpen(g)}>
              <span className="new-cover">
                <SmallIcon game={g} />
              </span>
              <span className="new-title">{g.title}</span>
              <span className="new-stores">
                {[...new Set(g.sources.filter((s) => !s.variant).map((s) => s.store))].map((st) => (
                  <StoreIcon key={st} store={st} size={13} />
                ))}
              </span>
              <span className="new-when">{formatLastPlayed(g.addedAt)}</span>
            </button>
          ))}
        </div>
      )}
    </section>
  );
}

// ---------- almost done ----------

function AlmostDone({ games, onOpen }: { games: Game[]; onOpen: (g: Game) => void }) {
  const list = useMemo(
    () =>
      games
        .filter((g) => g.achievements && g.achievements.total > 0)
        .map((g) => ({ g, ratio: g.achievements!.unlocked / g.achievements!.total }))
        .filter((x) => x.ratio >= 0.5 && x.ratio < 1)
        .sort((a, b) => b.ratio - a.ratio)
        .slice(0, 6),
    [games],
  );
  return (
    <section className="card home-card">
      <h2 className="home-card-title">Almost done</h2>
      <p className="muted small">Games closest to every achievement</p>
      {list.length === 0 ? (
        <p className="muted small home-empty">No games past halfway on achievements.</p>
      ) : (
        <div className="meters">
          {list.map(({ g, ratio }) => (
            <button key={g.id} className="meter-row" onClick={() => onOpen(g)}>
              <span className="meter-name">{g.title}</span>
              <span className="meter-track">
                <span style={{ width: `${ratio * 100}%` }} />
              </span>
              <span className="meter-figure">
                {g.achievements!.unlocked}/{g.achievements!.total}
              </span>
            </button>
          ))}
        </div>
      )}
    </section>
  );
}

// ---------- formatting ----------

/** "2 h 15 min", "45 min", "1,204 h". */
function formatHours(seconds: number): string {
  const minutes = Math.round(seconds / 60);
  if (minutes < 1) return "< 1 min";
  const h = Math.floor(minutes / 60);
  return h >= 100 ? `${h.toLocaleString()} h` : formatPlaytime(minutes);
}
