import type { ActivityData, Game, PlayedSession } from "./types";

/**
 * Dev-only: about a year of made-up sessions for real games in your library, so the home page's
 * activity charts can be tried with plenty of data. Deterministic (same data every time).
 *
 * Pattern: a handful of favorites get most of the time, a few others now and then; weekday
 * evenings and weekend afternoons, 20 minutes to 3 hours, some days off, and a streak up to today.
 */
export function mockActivity(games: Game[], since: number): ActivityData {
  const pool = games
    .filter((g) => g.playtimeMinutes > 0)
    .sort((a, b) => b.playtimeMinutes - a.playtimeMinutes)
    .slice(0, 14);
  if (pool.length === 0) return { sessions: [], trackingSince: null };

  const rand = seeded(42);
  const pickGame = () => {
    // Favorites (the first few) much more often than the rest.
    const r = rand();
    const i = r < 0.6 ? Math.floor(rand() * Math.min(3, pool.length)) : Math.floor(rand() * pool.length);
    return pool[i].id;
  };

  const today = new Date();
  today.setHours(0, 0, 0, 0);
  const days = 400;
  const sessions: PlayedSession[] = [];
  const now = Date.now() / 1000;

  for (let back = days; back >= 0; back--) {
    const day = new Date(today.getFullYear(), today.getMonth(), today.getDate() - back);
    const weekend = day.getDay() === 0 || day.getDay() === 6;
    // A streak for the last few days; otherwise play on ~60% of weekdays, ~80% of weekend days.
    const plays = back <= 4 || rand() < (weekend ? 0.8 : 0.6);
    if (!plays) continue;

    const count = 1 + Math.floor(rand() * (weekend ? 3 : 2));
    let hour = weekend ? 11 + rand() * 5 : 18 + rand() * 2.5;
    for (let n = 0; n < count; n++) {
      const minutes = 20 + Math.floor(rand() * rand() * 160);
      const start = day.getTime() / 1000 + Math.floor(hour * 3600);
      const end = Math.min(start + minutes * 60, now);
      if (end > start) sessions.push({ gameId: pickGame(), startedAt: start, endedAt: end });
      hour += minutes / 60 + 0.3 + rand() * 2;
    }
  }

  return {
    sessions: sessions.filter((s) => s.endedAt >= since),
    trackingSince: sessions[0]?.startedAt ?? null,
  };
}

/** A small seeded random generator (mulberry32). */
function seeded(seed: number): () => number {
  let a = seed;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
