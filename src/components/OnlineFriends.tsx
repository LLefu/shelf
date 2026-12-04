import { useEffect, useMemo, useState } from "react";
import { api } from "../api";
import type { Game, OnlineFriend } from "../types";
import { Avatar } from "./FriendsSection";
import { StoreIcon } from "./StoreIcon";

/** How often the strip checks who's online. */
const REFRESH_MS = 60_000;

/**
 * A thin strip of your Steam friends who are online, with what they're playing. Hidden when you're
 * not signed in to Steam or nobody's online. Click a friend to open their profile in Steam; when
 * they're playing a game in your library, its name opens that game's page.
 */
export function OnlineFriends({ games, onOpen }: { games: Game[]; onOpen: (game: Game) => void }) {
  const bySteamApp = useMemo(() => {
    const m = new Map<string, Game>();
    for (const g of games) for (const s of g.sources) if (s.store === "steam" && !s.variant) m.set(s.storeGameId, g);
    return m;
  }, [games]);
  const [friends, setFriends] = useState<OnlineFriend[] | null>(null);

  useEffect(() => {
    let live = true;
    const load = () =>
      api
        .onlineFriends()
        .then((f) => live && setFriends(f))
        .catch(() => {});
    load();
    const timer = window.setInterval(load, REFRESH_MS);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, []);

  if (!friends || friends.length === 0) return null;
  const inGame = friends.filter((f) => f.status === "in-game").length;

  return (
    <section className="online-friends" aria-label="Steam friends online">
      <div className="online-head">
        <StoreIcon store="steam" size={13} />
        <span className="online-label">Friends online</span>
        <span className="online-count" title={inGame > 0 ? `${inGame} in a game` : undefined}>
          {friends.length}
        </span>
      </div>
      <div
        className="online-list"
        // A mouse wheel scrolls the strip sideways.
        onWheel={(e) => {
          if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) e.currentTarget.scrollLeft += e.deltaY;
        }}
      >
        {friends.map((f) => {
          const owned = f.gameAppid ? bySteamApp.get(f.gameAppid) : undefined;
          return (
            // The whole card opens their profile; the name of a game you own opens its page instead.
            <div key={f.steamId} className={`online-friend ${f.status}`}>
              <button
                className="online-hit"
                onClick={() => api.openSteamProfile(f.steamId).catch(() => {})}
                title={`Open ${f.name}'s profile in Steam`}
                aria-label={`${f.name}, ${f.gameName ? `playing ${f.gameName}` : f.status}`}
              />
              <span className="friend-avatar">
                <Avatar friend={f} />
                <span className="status-dot" />
              </span>
              <span className="online-text">
                <span className="online-name">{f.name}</span>
                {owned ? (
                  <button className="link online-status online-game" onClick={() => onOpen(owned)} title={`Open ${owned.title}`}>
                    {f.gameName ?? owned.title}
                  </button>
                ) : (
                  <span className="online-status">
                    {f.status === "in-game" ? (f.gameName ?? "In a game") : f.status === "away" ? "Away" : "Online"}
                  </span>
                )}
              </span>
            </div>
          );
        })}
      </div>
    </section>
  );
}
