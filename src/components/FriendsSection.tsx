import { useEffect, useState } from "react";
import { api } from "../api";
import { formatPlaytime } from "../stores";
import type { Game, GameFriends, SteamFriend } from "../types";
import { Icon } from "./Icon";
import { StoreIcon } from "./StoreIcon";

/** Friends shown before "Show all". */
const FIRST = 5;

/**
 * Your Steam friends who own the game: who's playing it now, their hours and achievement
 * progress, and who has it on their wishlist. Hidden for games that aren't on Steam, when you're
 * not signed in to Steam, and when no friend has it.
 */
export function FriendsSection({ game, onError }: { game: Game; onError: (e: unknown) => void }) {
  const onSteam = game.sources.some((s) => s.store === "steam" && !s.variant);
  const [friends, setFriends] = useState<GameFriends | null>(null);
  const [loading, setLoading] = useState(onSteam);
  const [showAll, setShowAll] = useState(false);

  useEffect(() => {
    setFriends(null);
    setShowAll(false);
    if (!onSteam) return setLoading(false);
    let live = true;
    setLoading(true);
    api
      .gameFriends(game.id)
      .then((f) => live && setFriends(f))
      .catch(() => {})
      .finally(() => live && setLoading(false));
    return () => {
      live = false;
    };
  }, [game.id, onSteam]);

  if (loading)
    return (
      <section className="detail-section">
        <Heading />
        <div className="skeleton" />
        <div className="skeleton short" />
      </section>
    );
  if (!friends || (friends.owners.length === 0 && friends.wishlisted.length === 0)) return null;

  const { owners, wishlisted } = friends;
  const shown = showAll ? owners : owners.slice(0, FIRST);
  const playing = owners.filter((f) => f.status === "playing").length;
  const recent = owners.filter((f) => f.recentMinutes > 0).length;
  const open = (f: SteamFriend) => api.openSteamProfile(f.steamId).catch(onError);

  return (
    <section className="detail-section">
      <Heading />
      {owners.length > 0 && (
        <>
          <p className="friends-summary">
            {owners.length === 1 ? "1 friend owns this" : `${owners.length} friends own this`}
            {playing > 0 ? (
              <span className="friends-playing"> · {playing} playing now</span>
            ) : (
              recent > 0 && <> · {recent} played recently</>
            )}
          </p>
          <div className="friends">
            {shown.map((f) => (
              <FriendRow key={f.steamId} friend={f} onOpen={() => open(f)} />
            ))}
          </div>
          {owners.length > FIRST && (
            <button className="link friends-more" onClick={() => setShowAll(!showAll)}>
              {showAll ? "Show fewer" : `Show all ${owners.length}`}
            </button>
          )}
        </>
      )}
      {wishlisted.length > 0 && (
        <div className="friends-wishlist" title={wishlisted.map((f) => f.name).join(", ")}>
          <span className="avatar-stack">
            {wishlisted.slice(0, 4).map((f) => (
              <Avatar key={f.steamId} friend={f} />
            ))}
          </span>
          <span>
            On {wishlisted.length === 1 ? `${wishlisted[0].name}'s wishlist` : `${wishlisted.length} friends' wishlists`}
          </span>
        </div>
      )}
    </section>
  );
}

function Heading() {
  return (
    <h2 className="with-icon">
      <StoreIcon store="steam" size={12} />
      Steam friends
    </h2>
  );
}

function FriendRow({ friend: f, onOpen }: { friend: SteamFriend; onOpen: () => void }) {
  const a = f.achievements;
  return (
    <button className={`friend ${f.status}`} onClick={onOpen} title={`Open ${f.name}'s profile in Steam`}>
      <span className="friend-avatar">
        <Avatar friend={f} />
        {f.status !== "offline" && <span className="status-dot" />}
      </span>
      <span className="friend-info">
        <span className="friend-name">
          {f.name}
          <Icon name="external" size={11} />
        </span>
        <span className="friend-status">
          <span className="friend-state">{statusText(f)}</span>
          {f.recentMinutes > 0 && <> · {formatPlaytime(f.recentMinutes)} past 2 weeks</>}
        </span>
      </span>
      <span className="friend-stats">
        <span className="friend-time">{f.playtimeMinutes > 0 ? formatPlaytime(f.playtimeMinutes) : "Not played"}</span>
        {a && a.total > 0 && (
          <span className="friend-ach" title={`${a.unlocked} of ${a.total} achievements`}>
            <span className="friend-ach-bar">
              <span style={{ width: `${(100 * a.unlocked) / a.total}%` }} />
            </span>
            {a.unlocked}/{a.total}
          </span>
        )}
      </span>
    </button>
  );
}

export function Avatar({ friend }: { friend: Pick<SteamFriend, "name" | "avatarUrl"> }) {
  const [failed, setFailed] = useState(false);
  if (!friend.avatarUrl || failed) return <span className="avatar placeholder">{friend.name.slice(0, 1).toUpperCase()}</span>;
  return <img className="avatar" src={friend.avatarUrl} alt="" draggable={false} onError={() => setFailed(true)} />;
}

function statusText(f: SteamFriend): string {
  switch (f.status) {
    case "playing":
      return "Playing now";
    case "in-game":
      return "In another game";
    case "online":
      return "Online";
    case "away":
      return "Away";
    default:
      return f.lastOnline ? `Online ${ago(f.lastOnline)}` : "Offline";
  }
}

/** "5 min ago", "3 h ago", "yesterday", "4 days ago", or a date. */
function ago(ts: number): string {
  const s = Date.now() / 1000 - ts;
  if (s < 3600) return `${Math.max(1, Math.round(s / 60))} min ago`;
  if (s < 86400) return `${Math.round(s / 3600)} h ago`;
  const days = Math.floor(s / 86400);
  if (days === 1) return "yesterday";
  if (days < 30) return `${days} days ago`;
  return `on ${new Date(ts * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" })}`;
}
