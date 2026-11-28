import { Fragment } from "react";
import { STORES } from "../stores";
import type { Game, StoreId, StoreStatus } from "../types";

/**
 * Battle.net asks for your password again after about a day, so its expired sign-in isn't worth a
 * banner: its games stay, and Settings offers a refresh.
 */
const QUIET_EXPIRY: StoreId[] = ["battlenet"];

/** Stores that still show installed games without a sign-in (the others show nothing at all). */
const INSTALLED_WITHOUT_SIGN_IN: StoreId[] = ["steam", "gog", "ubisoft", "battlenet"];

interface Props {
  statuses: StoreStatus[];
  games: Game[];
  onSignIn: () => void;
}

/**
 * One banner for every store that needs signing in: sign-ins that expired, and stores that only
 * show installed games because you're not signed in. Hidden when nothing needs attention.
 */
export function SignInBanner({ statuses, games, onSignIn }: Props) {
  const expired = statuses.filter((s) => s.signInProblem && !QUIET_EXPIRY.includes(s.store)).map((s) => s.store);
  const installedOnly = statuses
    .filter((s) => !s.signedIn && INSTALLED_WITHOUT_SIGN_IN.includes(s.store))
    .map((s) => s.store)
    .filter((store) => games.some((g) => g.sources.some((src) => src.store === store && !src.variant)));
  if (expired.length === 0 && installedOnly.length === 0) return null;

  const stores = [...expired, ...installedOnly];
  return (
    <div className="banner">
      <p>
        {expired.length > 0 && (
          <>
            Your <Names stores={expired} /> sign-in{expired.length > 1 ? "s have" : " has"} expired.{" "}
          </>
        )}
        {installedOnly.length > 0 && (
          <>
            Only your <b>installed</b> <Names stores={installedOnly} /> games are shown.{" "}
          </>
        )}
        {installedOnly.length > 0 ? "Sign in to see every game you own, with playtime." : "Sign in again to keep your games up to date."}
      </p>
      <button className="btn primary small" onClick={onSignIn}>
        {stores.length === 1 ? `Sign in to ${STORES[stores[0]].name}` : "Sign in"}
      </button>
    </div>
  );
}

/** "Steam", "Steam and GOG", "Steam, GOG and Battle.net" with each name in bold. */
function Names({ stores }: { stores: StoreId[] }) {
  return (
    <>
      {stores.map((s, i) => (
        <Fragment key={s}>
          {i > 0 && (i === stores.length - 1 ? " and " : ", ")}
          <b>{STORES[s].name}</b>
        </Fragment>
      ))}
    </>
  );
}
