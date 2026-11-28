import { disable as disableAutostart, enable as enableAutostart, isEnabled as autostartEnabled } from "@tauri-apps/plugin-autostart";
import { openUrl } from "@tauri-apps/plugin-opener";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useState, type ReactNode } from "react";
import { api, errorMessage } from "../api";
import { Icon } from "./Icon";
import { SteamLoginDialog } from "./SteamLoginDialog";
import { StoreIcon } from "./StoreIcon";
import { formatLastPlayed } from "../stores";
import type { AccountStore, SteamSettings, StoreAccounts, StoreId, StoreStatus } from "../types";
import type { Updater } from "../updater";
import { ReleaseNotesDialog } from "./UpdateDialog";

interface Props {
  syncing: boolean;
  onSync: () => Promise<void>;
  updater: Updater;
  /** Opens the waiting update's changelog. */
  onOpenUpdate: () => void;
}

type Message = { ok: boolean; text: string } | null;

/**
 * Settings at a glance: every store as a tile in one grid, then General, Artwork and About side by
 * side. Columns wrap on narrow windows.
 */
export function SettingsPage({ syncing, onSync, updater, onOpenUpdate }: Props) {
  const [steam, setSteam] = useState<SteamSettings | null>(null);
  const [accounts, setAccounts] = useState<StoreAccounts | null>(null);
  const [statuses, setStatuses] = useState<StoreStatus[]>([]);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      const [s, a, st] = await Promise.all([api.getSteamSettings(), api.getStoreAccounts(), api.getStoreStatus()]);
      setSteam(s);
      setAccounts(a);
      setStatuses(st);
      return a;
    } catch (e) {
      setError(errorMessage(e));
      return null;
    }
  }, []);

  useEffect(() => {
    refresh();
    // The backend announces sign-ins and finished syncs, so tiles update even after a reload.
    const unlisten = [listen("accounts-changed", () => refresh()), listen("sync-finished", () => refresh())];
    return () => unlisten.forEach((p) => p.then((f) => f()));
  }, [refresh]);

  const status = (store: StoreId) => statuses.find((s) => s.store === store);
  const signedIn = statuses.filter((s) => s.signedIn).length;

  return (
    <div className="settings">
      <section className="settings-section">
        <header className="settings-section-head">
          <h2>Stores</h2>
          <p className="muted">
            {statuses.length ? `${signedIn} of ${statuses.length} signed in · ` : ""}
            Each store's own login page opens in a small window. Sign-ins stay in Windows Credential Manager.
          </p>
        </header>
        {error && <p className="error">{error}</p>}
        <div className="store-grid">
          <SteamTile steam={steam} expired={status("steam")?.signInProblem ?? false} onChanged={refresh} onSync={onSync} />
          {(["epic", "gog", "ea", "ubisoft", "battlenet"] as AccountStore[]).map((s) => (
            <AccountTile
              key={s}
              store={s}
              account={accounts ? accounts[s] : undefined}
              status={status(s)}
              onChanged={refresh}
            />
          ))}
        </div>
      </section>

      <div className="settings-grid">
        <GeneralCard syncing={syncing} onSync={onSync} />
        <SgdbCard />
        <AboutCard updater={updater} onOpenUpdate={onOpenUpdate} />
      </div>
    </div>
  );
}

// ---------- store tiles ----------

type TileState = "on" | "off" | "expired" | "loading";

/** One store: icon, name, a status pill, the account, one line of explanation and its button. */
function StoreTile({
  store,
  name,
  state,
  account,
  text,
  message,
  children,
}: {
  store: StoreId;
  name: string;
  state: TileState;
  account?: string | null;
  text: string;
  message: Message;
  children: ReactNode;
}) {
  const pill = { on: "Signed in", off: "Not signed in", expired: "Expired", loading: "…" }[state];
  return (
    <div className={`store-tile ${state}`}>
      <div className="store-tile-head">
        <span className="card-icon small">
          <StoreIcon store={store} size={17} />
        </span>
        <div className="store-tile-name">
          <h3>{name}</h3>
          {account && <span className="muted">{account}</span>}
        </div>
        <span className={`pill ${state}`}>{pill}</span>
      </div>
      <p className="store-tile-text">{text}</p>
      {message && <p className={`store-tile-msg ${message.ok ? "ok" : "error"}`}>{message.text}</p>}
      <div className="store-tile-actions">{children}</div>
    </div>
  );
}

function SteamTile({
  steam,
  expired,
  onChanged,
  onSync,
}: {
  steam: SteamSettings | null;
  expired: boolean;
  onChanged: () => Promise<unknown>;
  onSync: () => Promise<void>;
}) {
  const [signingIn, setSigningIn] = useState(false);
  const [message, setMessage] = useState<Message>(null);

  /** Called by the sign-in dialog once Steam confirmed the sign-in. */
  const onSignedIn = async () => {
    setSigningIn(false);
    setMessage({ ok: true, text: "Signed in. Syncing your Steam library…" });
    try {
      await onChanged();
      await onSync();
      setMessage({ ok: true, text: "Signed in and synced." });
    } catch (e) {
      setMessage({ ok: false, text: errorMessage(e) });
    }
  };

  const signOut = async () => {
    try {
      await api.steamSignOut();
      await onChanged();
      setMessage({ ok: true, text: "Signed out. Borrowed games stay until you sign in again." });
    } catch (e) {
      setMessage({ ok: false, text: errorMessage(e) });
    }
  };

  const state: TileState = !steam ? "loading" : steam.signedIn ? (expired ? "expired" : "on") : "off";
  return (
    <StoreTile
      store="steam"
      name="Steam"
      state={state}
      account={steam && !steam.steamInstalled ? "Steam app not found on this PC" : null}
      text={
        steam?.signedIn
          ? "Every game you own, family games, playtime and achievements."
          : "Installed games are always found. Sign in for your whole library, family games, playtime and achievements."
      }
      message={message}
    >
      {signingIn && <SteamLoginDialog onClose={() => setSigningIn(false)} onSignedIn={onSignedIn} />}
      {steam?.signedIn ? (
        <>
          <button className="btn ghost small" onClick={signOut}>
            Sign out
          </button>
          {expired && (
            <button className="btn primary small" onClick={() => setSigningIn(true)}>
              Sign in again
            </button>
          )}
        </>
      ) : (
        <button className="btn primary small" onClick={() => setSigningIn(true)} disabled={!steam}>
          Sign in
        </button>
      )}
    </StoreTile>
  );
}

const ACCOUNT_INFO: Record<AccountStore, { name: string; signedOut: string; signedIn: string }> = {
  epic: {
    name: "Epic Games",
    signedOut: "Sign in to see every Epic game you own, with playtime.",
    signedIn: "Every game you own, with playtime.",
  },
  gog: {
    name: "GOG",
    signedOut: "Installed games are found either way. Sign in to see every GOG game you own.",
    signedIn: "Every game you own. Shelf tracks the playtime.",
  },
  ea: {
    name: "EA app",
    signedOut: "Sign in to see every game you own on the EA app.",
    signedIn: "Every game you own. Shelf tracks the playtime.",
  },
  ubisoft: {
    name: "Ubisoft Connect",
    signedOut: "Installed games are found either way. Sign in to see every game you own.",
    signedIn: "Every game you own. Shelf tracks the playtime.",
  },
  battlenet: {
    name: "Battle.net",
    signedOut: "Installed games are found either way. Sign in to see every game on your account.",
    signedIn: "Every game on your account. Shelf tracks the playtime.",
  },
};

/** Stores that sign in through their own login page (Epic, GOG, EA, Ubisoft, Battle.net). */
function AccountTile({
  store,
  account,
  status,
  onChanged,
}: {
  store: AccountStore;
  /** Display name when signed in, null when not, undefined while loading. */
  account: string | null | undefined;
  status: StoreStatus | undefined;
  onChanged: () => Promise<StoreAccounts | null>;
}) {
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<Message>(null);
  const info = ACCOUNT_INFO[store];

  const signIn = async () => {
    setBusy(true);
    setMessage(null);
    try {
      await api.storeSignIn(store);
      await onChanged();
      setMessage({ ok: true, text: "Signed in. Your games are being added." });
    } catch (e) {
      // The sign-in may still have gone through (e.g. the page lost its connection meanwhile).
      const now = await onChanged();
      setMessage(now?.[store] ? { ok: true, text: "Signed in. Your games are being added." } : { ok: false, text: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  const signOut = async () => {
    try {
      await api.storeSignOut(store);
      await onChanged();
      setMessage({ ok: true, text: `Signed out. Your ${info.name} games leave on the next sync.` });
    } catch (e) {
      setMessage({ ok: false, text: errorMessage(e) });
    }
  };

  const expired = !!account && (status?.signInProblem ?? false);
  const state: TileState = account === undefined ? "loading" : !account ? "off" : expired ? "expired" : "on";
  const updated = status?.listUpdatedAt;
  const text = expired
    ? store === "battlenet"
      ? `Battle.net wants your password again after a day. Your games stay; sign in to pick up new ones${updated ? ` (list from ${formatLastPlayed(updated).toLowerCase()})` : ""}.`
      : "Your sign-in expired. Sign in again to keep your games up to date."
    : account
      ? info.signedIn
      : info.signedOut;

  return (
    <StoreTile
      store={store}
      name={info.name}
      state={state}
      account={account && account !== "Signed in" ? account : null}
      text={text}
      message={message}
    >
      {account ? (
        <>
          <button className="btn ghost small" onClick={signOut} disabled={busy}>
            Sign out
          </button>
          {expired && (
            <button className="btn primary small" onClick={signIn} disabled={busy}>
              {busy ? "Waiting…" : "Sign in again"}
            </button>
          )}
        </>
      ) : (
        <button className="btn primary small" onClick={signIn} disabled={busy || account === undefined}>
          {busy ? "Waiting for sign-in…" : "Sign in"}
        </button>
      )}
    </StoreTile>
  );
}

// ---------- general ----------

function GeneralCard({ syncing, onSync }: { syncing: boolean; onSync: () => Promise<void> }) {
  const [closeToTray, setCloseToTray] = useState(true);
  /** "Start with Windows" (null while loading). */
  const [autostart, setAutostart] = useState<boolean | null>(null);
  const [message, setMessage] = useState<Message>(null);

  useEffect(() => {
    api
      .getSettings()
      .then((s) => setCloseToTray(s.closeToTray !== "false"))
      .catch(() => {});
    autostartEnabled()
      .then(setAutostart)
      .catch(() => setAutostart(false));
  }, []);

  const toggleAutostart = async (on: boolean) => {
    setAutostart(on);
    try {
      await (on ? enableAutostart() : disableAutostart());
    } catch (e) {
      setAutostart(!on);
      setMessage({ ok: false, text: errorMessage(e) });
    }
  };

  const toggleCloseToTray = (on: boolean) => {
    setCloseToTray(on);
    api.setSetting("closeToTray", String(on)).catch((e) => setMessage({ ok: false, text: errorMessage(e) }));
  };

  return (
    <section className="card">
      <CardHead icon="settings" title="General" sub="Shelf syncs every store each time it starts." />
      <label className="toggle-row">
        <input
          type="checkbox"
          checked={autostart ?? false}
          disabled={autostart === null || import.meta.env.DEV}
          onChange={(e) => toggleAutostart(e.target.checked)}
        />
        <span>
          Start with Windows
          <span className="hint">
            {import.meta.env.DEV
              ? "Only in the installed app (a dev build would start itself at login)."
              : "Starts quietly in the tray, so playtime is tracked from the moment you log in."}
          </span>
        </span>
      </label>
      <label className="toggle-row">
        <input type="checkbox" checked={closeToTray} onChange={(e) => toggleCloseToTray(e.target.checked)} />
        <span>
          Keep running in the tray when closed
          <span className="hint">Keeps tracking playtime with the window closed. Quit from the tray icon's menu.</span>
        </span>
      </label>
      {message && <p className={message.ok ? "ok" : "error"}>{message.text}</p>}
      <div className="row card-foot">
        <button className="btn small" onClick={() => onSync()} disabled={syncing}>
          {syncing ? "Syncing…" : "Sync now"}
        </button>
      </div>
    </section>
  );
}

// ---------- artwork ----------

/** SteamGridDB key: fills in missing posters and powers "Change cover…". */
function SgdbCard() {
  const [hasKey, setHasKey] = useState<boolean | null>(null);
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<Message>(null);

  useEffect(() => {
    api.getSgdbSettings().then(setHasKey).catch((e) => setMessage({ ok: false, text: errorMessage(e) }));
  }, []);

  const save = async () => {
    setBusy(true);
    setMessage(null);
    try {
      setHasKey(await api.saveSgdbKey(key));
      setKey("");
      setMessage({ ok: true, text: "Saved. Missing posters are being fetched." });
    } catch (e) {
      setMessage({ ok: false, text: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    try {
      setHasKey(await api.disconnectSgdb());
      setMessage({ ok: true, text: "Key removed." });
    } catch (e) {
      setMessage({ ok: false, text: errorMessage(e) });
    }
  };

  return (
    <section className="card">
      <CardHead icon="grid" title="Artwork" sub={`SteamGridDB · ${hasKey ? "key saved" : "not set up"}`} />
      <p className="muted small">Fills in posters stores don't have, and gives you more choice in "Change cover…".</p>
      <form
        className="sgdb-form"
        onSubmit={(e) => {
          e.preventDefault();
          save();
        }}
      >
        <input
          type="password"
          value={key}
          onChange={(e) => setKey(e.target.value)}
          placeholder={hasKey ? "Enter a new key to replace it" : "API key (32 characters)"}
          aria-label="SteamGridDB API key"
          autoComplete="off"
          spellCheck={false}
        />
        <button type="submit" className="btn primary small" disabled={busy || !key.trim()}>
          {busy ? "Checking…" : "Save"}
        </button>
      </form>
      <span className="hint">
        Free at{" "}
        <a href="#" onClick={(e) => (e.preventDefault(), openUrl("https://www.steamgriddb.com/profile/preferences/api"))}>
          steamgriddb.com → Preferences → API
        </a>
        .
      </span>
      {message && <p className={message.ok ? "ok" : "error"}>{message.text}</p>}
      {hasKey && (
        <div className="row card-foot">
          <button type="button" className="btn ghost danger small" onClick={remove} disabled={busy}>
            Remove key
          </button>
        </div>
      )}
    </section>
  );
}

// ---------- about ----------

/** Version, update check and release notes. */
function AboutCard({ updater, onOpenUpdate }: { updater: Updater; onOpenUpdate: () => void }) {
  const s = updater.status;
  const [notesOpen, setNotesOpen] = useState(false);
  return (
    <section className="card">
      <CardHead icon="download" title="About Shelf" sub={updater.version ? `Version ${updater.version}` : " "} />
      {s.kind === "upToDate" && <p className="ok">You have the latest version.</p>}
      {s.kind === "error" && <p className="error">Couldn't check for updates: {s.message}</p>}
      {(s.kind === "idle" || s.kind === "checking") && (
        <p className="muted small">Shelf checks for updates by itself and shows what's new before you update.</p>
      )}
      <div className="row card-foot">
        {s.kind === "available" || s.kind === "downloading" ? (
          <button className="btn primary small" onClick={onOpenUpdate}>
            <Icon name="download" size={14} /> Shelf {s.update.version} is available
          </button>
        ) : (
          <button className="btn small" onClick={() => updater.checkNow(true)} disabled={s.kind === "checking"}>
            {s.kind === "checking" ? "Checking…" : "Check for updates"}
          </button>
        )}
        <button className="btn ghost small" onClick={() => setNotesOpen(true)}>
          Release notes
        </button>
      </div>
      {notesOpen && <ReleaseNotesDialog onClose={() => setNotesOpen(false)} />}
    </section>
  );
}

function CardHead({ icon, title, sub }: { icon: string; title: string; sub: string }) {
  return (
    <header className="card-head">
      <span className="card-icon small">
        <Icon name={icon} size={16} />
      </span>
      <div>
        <h2>{title}</h2>
        <p className="muted">{sub}</p>
      </div>
    </header>
  );
}
