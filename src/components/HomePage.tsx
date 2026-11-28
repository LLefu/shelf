import { useEffect, useMemo, useState } from "react";
import { api } from "../api";
import { STORES, STORE_ORDER, formatLastPlayed, formatPlaytime } from "../stores";
import type { ActivityData, Game, StoreId } from "../types";
import { Cover } from "./Cover";
import { Icon } from "./Icon";
import { StoreIcon } from "./StoreIcon";

interface Props {
  games: Game[];
  /** Running games -> session start (unix seconds). */
  running: Map<number, number>;
  onOpen: (game: Game) => void;
  /** Plays or installs; (x, y) is where to ask which store when several can install it. */
  onLaunch: (game: Game, x?: number, y?: number) => void;
}

/**
 * The home page: what you played last, your library at a glance, all-time charts, then your
 * activity in a chosen period (from Shelf's own session tracking) and a few things to play next.
 */
export function HomePage({ games, running, onOpen, onLaunch }: Props) {
  return (
    <div className="home">
      <ContinuePlaying games={games} running={running} onOpen={onOpen} onLaunch={onLaunch} />
      <LibraryStats games={games} />
      <div className="home-pair">
        <MostPlayed games={games} onOpen={onOpen} />
        <PlaytimeByStore games={games} />
      </div>
      <Activity games={games} running={running} onOpen={onOpen} />
      <div className="home-pair">
        <AlmostDone games={games} onOpen={onOpen} />
        <Backlog games={games} onOpen={onOpen} onLaunch={onLaunch} />
      </div>
    </div>
  );
}

// ---------- continue playing ----------

function ContinuePlaying({ games, running, onOpen, onLaunch }: Props) {
  const recent = useMemo(
    () =>
      games
        .filter((g) => running.has(g.id) || g.lastPlayed)
        .sort((a, b) => Number(running.has(b.id)) - Number(running.has(a.id)) || (b.lastPlayed ?? 0) - (a.lastPlayed ?? 0))
        .slice(0, 12),
    [games, running],
  );
  if (recent.length === 0) return null;
  return (
    <section className="home-section">
      <h2 className="home-title">Continue playing</h2>
      <div className="recent-row">
        {recent.map((g) => {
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

function LibraryStats({ games }: { games: Game[] }) {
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
        <Tile label="Total playtime" value={formatHours(s.minutes * 60)} sub="all stores together" />
        <Tile label="Games" value={games.length.toLocaleString()} sub={`${s.installed} installed`} />
        <Tile label="Never played" value={s.never.toLocaleString()} sub={`${pct}% of your library`} />
        {s.withAch > 0 && (
          <Tile label="Achievements" value={s.unlocked.toLocaleString()} sub={`${s.perfect} ${s.perfect === 1 ? "game" : "games"} at 100%`} />
        )}
      </div>
    </section>
  );
}

function Tile({ label, value, sub }: { label: string; value: string; sub?: string }) {
  return (
    <div className="stat">
      <div className="stat-label">{label}</div>
      <div className="stat-value">{value}</div>
      {sub && <div className="stat-sub">{sub}</div>}
    </div>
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
          <Row key={b.key} className="ranked-row" onClick={b.onClick} title={`${b.label}: ${b.display}`}>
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

function PlaytimeByStore({ games }: { games: Game[] }) {
  const bars = useMemo(() => {
    const minutes = new Map<StoreId, number>();
    const counts = new Map<StoreId, number>();
    for (const g of games) {
      for (const s of g.sources) {
        minutes.set(s.store, (minutes.get(s.store) ?? 0) + s.playtimeMinutes);
        if (!s.variant) counts.set(s.store, (counts.get(s.store) ?? 0) + 1);
      }
    }
    return STORE_ORDER.filter((s) => (minutes.get(s) ?? 0) > 0)
      .map((s) => ({
        key: s,
        label: STORES[s].name,
        value: minutes.get(s)!,
        display: formatPlaytime(minutes.get(s)!),
        icon: <StoreIcon store={s} size={14} />,
      }))
      .sort((a, b) => b.value - a.value);
  }, [games]);
  return (
    <section className="card home-card">
      <h2 className="home-card-title">Playtime by store</h2>
      <p className="muted small">What each store reports, plus what Shelf tracked</p>
      <RankedBars bars={bars} empty="No playtime yet." />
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

function Activity({ games, running, onOpen }: { games: Game[]; running: Map<number, number>; onOpen: (g: Game) => void }) {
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
      api
        .activity(since)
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
  }, [since, runningKey]);

  const byId = useMemo(() => new Map(games.map((g) => [g.id, g])), [games]);

  // Sessions split over the buckets they overlap (a session past midnight counts for both days).
  const stats = useMemo(() => {
    const filled = frame.map((b) => ({ ...b, seconds: 0, perGame: new Map<number, number>() }));
    const perGame = new Map<number, number>();
    let sessions = 0;
    let longest: { seconds: number; gameId: number } | null = null;
    for (const s of data?.sessions ?? []) {
      const start = Math.max(s.startedAt, since);
      if (s.endedAt <= start) continue;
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
    return { filled, perGame, sessions, longest, total };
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
        <div className="home-pair wide-left">
          <section className="card home-card">
            <h2 className="home-card-title">Time played</h2>
            <p className="muted small">
              Per {period === "90d" ? "week" : period === "12m" ? "month" : "day"}
            </p>
            <ActivityChart buckets={stats.filled} byId={byId} />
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

/** Columns of time played per bucket, with a hairline grid and a tooltip per column. */
function ActivityChart({ buckets, byId }: { buckets: Bucket[]; byId: Map<number, Game> }) {
  const [hover, setHover] = useState<number | null>(null);
  const maxSeconds = Math.max(...buckets.map((b) => b.seconds), 0);
  const ticks = niceTicks(maxSeconds / 3600);
  const top = ticks[ticks.length - 1] * 3600 || 1;
  const hovered = hover == null ? null : buckets[hover];

  return (
    <div className="chart">
      <div className="chart-plot">
        {ticks.map((t) => (
          <div key={t} className="chart-grid" style={{ bottom: `${(100 * t * 3600) / top}%` }}>
            <span>{t === 0 ? "0" : `${t} h`}</span>
          </div>
        ))}
        <div className="chart-columns">
          {buckets.map((b, i) => (
            <div
              key={b.start.getTime()}
              className={`chart-slot${hover === i ? " hover" : ""}`}
              tabIndex={0}
              aria-label={`${b.name}: ${b.seconds ? formatHours(b.seconds) : "nothing played"}`}
              onPointerEnter={() => setHover(i)}
              onPointerLeave={() => setHover(null)}
              onFocus={() => setHover(i)}
              onBlur={() => setHover(null)}
            >
              {b.seconds > 0 && <span className="chart-col" style={{ height: `${Math.max(1.5, (100 * b.seconds) / top)}%` }} />}
            </div>
          ))}
        </div>
        {hovered && hover != null && (
          <div
            className="chart-tip"
            style={{ left: `${((hover + 0.5) / buckets.length) * 100}%` }}
            data-side={hover > buckets.length / 2 ? "left" : "right"}
          >
            <strong>{hovered.seconds ? formatHours(hovered.seconds) : "Nothing played"}</strong>
            <span className="muted">{hovered.name}</span>
            {[...hovered.perGame.entries()]
              .sort((a, b) => b[1] - a[1])
              .slice(0, 3)
              .map(([id, s]) => (
                <span key={id} className="chart-tip-row">
                  <span className="chart-tip-key" />
                  <span className="chart-tip-name">{byId.get(id)?.title ?? "Removed game"}</span>
                  <span>{formatHours(s)}</span>
                </span>
              ))}
          </div>
        )}
      </div>
      <div className="chart-ticks">
        {buckets.map((b) => (
          <span key={b.start.getTime()}>{b.tick}</span>
        ))}
      </div>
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

// ---------- backlog ----------

function Backlog({ games, onOpen, onLaunch }: { games: Game[]; onOpen: (g: Game) => void; onLaunch: Props["onLaunch"] }) {
  const unplayed = useMemo(() => games.filter((g) => g.installed && g.playtimeMinutes <= 0 && !g.lastPlayed), [games]);
  const [pickId, setPickId] = useState<number | null>(null);
  const pick = unplayed.find((g) => g.id === pickId) ?? null;

  const another = () => {
    const others = unplayed.filter((g) => g.id !== pickId);
    if (others.length) setPickId(others[Math.floor(Math.random() * others.length)].id);
  };

  return (
    <section className="card home-card">
      <h2 className="home-card-title">From your backlog</h2>
      <p className="muted small">
        {unplayed.length
          ? `${unplayed.length} installed ${unplayed.length === 1 ? "game" : "games"} you haven't played yet`
          : "Every installed game has been played. Nice."}
      </p>
      {pick ? (
        <div className="pick">
          <div className="pick-cover" onClick={() => onOpen(pick)}>
            <Cover path={pick.coverPath} title={pick.title} />
          </div>
          <div className="pick-info">
            <h3>{pick.title}</h3>
            <div className="pick-stores">
              {[...new Set(pick.sources.filter((s) => !s.variant).map((s) => s.store))].map((s) => (
                <StoreIcon key={s} store={s} size={14} />
              ))}
            </div>
            <div className="row">
              <button className="btn primary small" onClick={() => onLaunch(pick)}>
                <Icon name="play" size={12} /> Play
              </button>
              <button className="btn small" onClick={() => onOpen(pick)}>
                Details
              </button>
              {unplayed.length > 1 && (
                <button className="btn ghost small" onClick={another}>
                  Another
                </button>
              )}
            </div>
          </div>
        </div>
      ) : (
        unplayed.length > 0 && (
          <div className="row">
            <button className="btn primary small" onClick={another}>
              Pick for me
            </button>
          </div>
        )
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
