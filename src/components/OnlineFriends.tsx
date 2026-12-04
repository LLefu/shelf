import { useEffect, useState } from "react";
import { api } from "../api";
import type { OnlineFriend } from "../types";
import { Avatar } from "./FriendsSection";
import { StoreIcon } from "./StoreIcon";

/** How often the strip checks who's online. */
const REFRESH_MS = 60_000;

/**
 * A thin strip of your Steam friends who are online, with what they're playing. Hidden when you're
 * not signed in to Steam or nobody's online. Click a friend to open their profile in Steam.
 */
export function OnlineFriends() {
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
        {friends.map((f) => (
          <button
            key={f.steamId}
            className={`online-friend ${f.status}`}
            onClick={() => api.openSteamProfile(f.steamId).catch(() => {})}
            title={`${f.name}${f.gameName ? ` · playing ${f.gameName}` : ""}\nOpen their profile in Steam`}
          >
            <span className="friend-avatar">
              <Avatar friend={f} />
              <span className="status-dot" />
            </span>
            <span className="online-text">
              <span className="online-name">{f.name}</span>
              <span className="online-status">
                {f.status === "in-game" ? (f.gameName ?? "In a game") : f.status === "away" ? "Away" : "Online"}
              </span>
            </span>
          </button>
        ))}
      </div>
    </section>
  );
}
