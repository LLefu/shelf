import { disable as disableAutostart, enable as enableAutostart, isEnabled as autostartEnabled } from "@tauri-apps/plugin-autostart";
import { openUrl } from "@tauri-apps/plugin-opener";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useState } from "react";
import { api, errorMessage } from "../api";
import { Icon } from "./Icon";
import { SteamLoginDialog } from "./SteamLoginDialog";
import { StoreIcon } from "./StoreIcon";
import { formatLastPlayed } from "../stores";
import type { AccountStore, SteamSettings, StoreStatus } from "../types";
import { RELEASES_URL, type Updater } from "../updater";

interface Props {
  syncing: boolean;
  onSync: () => Promise<void>;
  updater: Updater;
  /** Opens the waiting update's changelog. */
  onOpenUpdate: () => void;
}

export function SettingsPage({ syncing, onSync, updater, onOpenUpdate }: Props) {
  const [steam, setSteam] = useState<SteamSettings | null>(null);
  const [status, setStatus] = useState<{ ok: boolean; text: string } | null>(null);
  const [signingIn, setSigningIn] = useState(false);
  const [closeToTray, setCloseToTray] = useState(true);
  /** "Start with Windows" (null while loading). */
  const [autostart, setAutostart] = useState<boolean | null>(null);

  useEffect(() => {
    api
      .getSteamSettings()
      .then(setSteam)
      .catch((e) => setStatus({ ok: false, text: errorMessage(e) }));
    api
      .getSettings()
      .then((s) => setCloseToTray(s.closeToTray !== "false"))
      .catch(() => {});
    autostartEnabled()
      .then(setAutostart)
      .catch(() => setAutostart(false));
  }, []);

  /** Called by the sign-in dialog once Steam confirmed the sign-in. */
  const onSignedIn = async () => {
    setSigningIn(false);
    setStatus({ ok: true, text: "Signed in. Syncing your Steam library…" });
    try {
      const s = await api.getSteamSettings();
      setSteam(s);
      await onSync();
      setStatus({ ok: true, text: "Signed in and synced." });
    } catch (e) {
      setStatus({ ok: false, text: errorMessage(e) });
    }
  };

  const signOut = async () => {
    try {
      setSteam(await api.steamSignOut());
      setStatus({ ok: true, text: "Signed out of Steam. Borrowed games stay until the next sync after signing in again." });
    } catch (e) {
      setStatus({ ok: false, text: errorMessage(e) });
    }
  };

  const toggleAutostart = async (on: boolean) => {
    setAutostart(on);
    try {
      await (on ? enableAutostart() : disableAutostart());
    } catch (e) {
      setAutostart(!on);
      setStatus({ ok: false, text: errorMessage(e) });
    }
  };

  const toggleCloseToTray = (on: boolean) => {
    setCloseToTray(on);
    api.setSetting("closeToTray", String(on)).catch((e) => setStatus({ ok: false, text: errorMessage(e) }));
  };

  return (
    <div className="settings">
      {signingIn && <SteamLoginDialog onClose={() => setSigningIn(false)} onSignedIn={onSignedIn} />}
      <section className="card">
        <header className="card-head">
          <span className="card-icon"><StoreIcon store="steam" size={20} /></span>
          <div>
            <h2>Steam</h2>
            <p className="muted">
              {steam?.signedIn ? "Signed in" : "Not signed in"} ·{" "}
              {steam?.steamInstalled ? "Steam is installed on this PC" : "Steam not found on this PC"}
            </p>
          </div>
        </header>

        <div className="signin-row">
          <p className="muted small">
            {steam?.signedIn
              ? "Shelf sees every game you own, games shared with you through Steam Families, your playtime and achievements."
              : "Installed Steam games are always detected. Sign in to also see every game you own, your family library, playtime and achievements. Scan a QR code with the Steam app, or use your password."}
          </p>
          {steam?.signedIn ? (
            <button className="btn ghost" onClick={signOut}>
              Sign out
            </button>
          ) : (
            <button className="btn primary" onClick={() => setSigningIn(true)}>
              Sign in to Steam
            </button>
          )}
        </div>

        {status && <p className={status.ok ? "ok" : "error"}>{status.text}</p>}
      </section>

      <StoreAccountCard store="epic" />
      <StoreAccountCard store="gog" />
      <StoreAccountCard store="ea" />
      <StoreAccountCard store="ubisoft" />
      <StoreAccountCard store="battlenet" />

      <SgdbCard />

      <section className="card">
        <header className="card-head">
          <div>
            <h2>Library</h2>
            <p className="muted">Shelf syncs every store each time it starts.</p>
          </div>
        </header>
        <label className="toggle-row">
          <input
            type="checkbox"
            checked={autostart ?? false}
            disabled={autostart === null || import.meta.env.DEV}
            onChange={(e) => toggleAutostart(e.target.checked)}
          />
          <span>
            Start Shelf when Windows starts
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
            Keep Shelf running in the tray when the window is closed
            <span className="hint">
              Needed to keep tracking playtime while Shelf's window is closed. Quit from the tray icon's menu.
            </span>
          </span>
        </label>
        <div className="row">
          <button className="btn" onClick={() => onSync()} disabled={syncing}>
            {syncing ? "Syncing…" : "Sync now"}
          </button>
        </div>
      </section>

      <AboutCard updater={updater} onOpenUpdate={onOpenUpdate} />
    </div>
  );
}

/** Version, update check and release notes. */
function AboutCard({ updater, onOpenUpdate }: { updater: Updater; onOpenUpdate: () => void }) {
  const s = updater.status;
  return (
    <section className="card">
      <header className="card-head">
        <div>
          <h2>About Shelf</h2>
          <p className="muted">{updater.version ? `Version ${updater.version}` : " "}</p>
        </div>
      </header>
      <div className="row">
        {s.kind === "available" || s.kind === "downloading" ? (
          <button className="btn primary" onClick={onOpenUpdate}>
            <Icon name="download" /> Shelf {s.update.version} is available
          </button>
        ) : (
          <button className="btn" onClick={() => updater.checkNow(true)} disabled={s.kind === "checking"}>
            {s.kind === "checking" ? "Checking…" : "Check for updates"}
          </button>
        )}
        <button className="btn ghost" onClick={() => openUrl(RELEASES_URL)}>
          All release notes
        </button>
      </div>
      {s.kind === "upToDate" && <p className="ok">You have the latest version.</p>}
      {s.kind === "error" && <p className="error">Couldn't check for updates: {s.message}</p>}
    </section>
  );
}

/** SteamGridDB key: fills in missing posters and powers "Change cover…". */
function SgdbCard() {
  const [hasKey, setHasKey] = useState<boolean | null>(null);
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<{ ok: boolean; text: string } | null>(null);

  useEffect(() => {
    api.getSgdbSettings().then(setHasKey).catch((e) => setStatus({ ok: false, text: errorMessage(e) }));
  }, []);

  const save = async () => {
    setBusy(true);
    setStatus(null);
    try {
      setHasKey(await api.saveSgdbKey(key));
      setKey("");
      setStatus({ ok: true, text: "Saved. Missing posters are being fetched in the background." });
    } catch (e) {
      setStatus({ ok: false, text: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    try {
      setHasKey(await api.disconnectSgdb());
      setStatus({ ok: true, text: "Key removed." });
    } catch (e) {
      setStatus({ ok: false, text: errorMessage(e) });
    }
  };

  return (
    <section className="card">
      <header className="card-head">
        <span className="card-icon">
          <Icon name="grid" size={18} />
        </span>
        <div>
          <h2>SteamGridDB</h2>
          <p className="muted">{hasKey ? "Key saved" : "Not set up"} · community artwork</p>
        </div>
      </header>
      <p className="muted small">
        Fills in posters Steam doesn't have, and lets you pick a different cover for any game (right-click → Change cover…).
      </p>
      <form
        className="dialog-fields"
        onSubmit={(e) => {
          e.preventDefault();
          save();
        }}
      >
        <label>
          API key
          <input
            type="password"
            value={key}
            onChange={(e) => setKey(e.target.value)}
            placeholder={hasKey ? "Saved. Enter a new key to replace it" : "32-character key"}
            autoComplete="off"
            spellCheck={false}
          />
          <span className="hint">
            Free at{" "}
            <a href="#" onClick={(e) => (e.preventDefault(), openUrl("https://www.steamgriddb.com/profile/preferences/api"))}>
              steamgriddb.com → Preferences → API
            </a>
            . Stored in Windows Credential Manager.
          </span>
        </label>
        {status && <p className={status.ok ? "ok" : "error"}>{status.text}</p>}
        <div className="row end">
          {hasKey && (
            <button type="button" className="btn ghost danger" onClick={remove} disabled={busy}>
              Remove key
            </button>
          )}
          <button type="submit" className="btn primary" disabled={busy || !key.trim()}>
            {busy ? "Checking…" : "Save"}
          </button>
        </div>
      </form>
    </section>
  );
}

const ACCOUNT_INFO: Record<AccountStore, { name: string; signedOut: string; signedIn: string }> = {
  epic: {
    name: "Epic Games",
    signedOut:
      "Sign in to see every game you own on Epic, with playtime. Epic's own login page opens in a small window and closes by itself when you're done.",
    signedIn: "Shelf sees every game you own on Epic, with playtime. Installed games are detected from the Epic launcher.",
  },
  gog: {
    name: "GOG",
    signedOut:
      "Sign in to see every game you own on GOG. Installed GOG games are detected either way. GOG's own login page opens in a small window and closes by itself when you're done.",
    signedIn: "Shelf sees every game you own on GOG. Installed games launch directly and their playtime is tracked by Shelf.",
  },
  ea: {
    name: "EA",
    signedOut:
      "Sign in to see every game you own on the EA app. EA's own login page opens in a small window and closes by itself when you're done.",
    signedIn: "Shelf sees every game you own on EA. Games launch through the EA app and their playtime is tracked by Shelf.",
  },
  ubisoft: {
    name: "Ubisoft Connect",
    signedOut:
      "Sign in to see every game you own on Ubisoft Connect. Installed games are detected either way. Ubisoft's own login page opens in a small window and closes by itself when you're done.",
    signedIn:
      "Shelf sees every game you own on Ubisoft Connect. Games launch through Ubisoft Connect and their playtime is tracked by Shelf.",
  },
  battlenet: {
    name: "Battle.net",
    signedOut:
      "Sign in to see every game on your Battle.net account. Installed games are detected either way. Blizzard's own login page opens in a small window and closes by itself when you're done.",
    signedIn: "Shelf sees every game on your Battle.net account. Games launch through Battle.net and their playtime is tracked by Shelf.",
  },
};

/** Sign-in card for stores that use their own login page (Epic, GOG, EA, Ubisoft, Battle.net). */
function StoreAccountCard({ store }: { store: AccountStore }) {
  const [account, setAccount] = useState<string | null | undefined>(undefined);
  /** Whether the sign-in expired, and (Battle.net) when the game list was last fetched. */
  const [storeState, setStoreState] = useState<StoreStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<{ ok: boolean; text: string } | null>(null);
  const info = ACCOUNT_INFO[store];

  const refreshAccount = useCallback(
    () =>
      api
        .getStoreAccounts()
        .then((a) => {
          setAccount(a[store]);
          return a[store];
        })
        .catch((e) => {
          setStatus({ ok: false, text: errorMessage(e) });
          return null;
        }),
    [store],
  );

  useEffect(() => {
    const loadState = () =>
      api
        .getStoreStatus()
        .then((all) => setStoreState(all.find((s) => s.store === store) ?? null))
        .catch(() => {});
    loadState();
    const unlistenSync = listen("sync-finished", loadState);
    const unlistenAccounts = listen("accounts-changed", loadState);
    return () => {
      unlistenSync.then((f) => f());
      unlistenAccounts.then((f) => f());
    };
  }, [store]);

  useEffect(() => {
    refreshAccount();
    // The backend announces sign-ins itself, so the card updates even if this page was reloaded.
    const unlisten = listen("accounts-changed", () => refreshAccount());
    return () => {
      unlisten.then((f) => f());
    };
  }, [refreshAccount]);

  const signIn = async () => {
    setBusy(true);
    setStatus(null);
    try {
      const a = await api.storeSignIn(store);
      setAccount(a[store]);
      setStatus({ ok: true, text: "Signed in. Your games are being added in the background." });
    } catch (e) {
      // The sign-in may still have gone through (e.g. the page lost its connection meanwhile).
      const now = await refreshAccount();
      setStatus(
        now
          ? { ok: true, text: "Signed in. Your games are being added in the background." }
          : { ok: false, text: errorMessage(e) },
      );
    } finally {
      setBusy(false);
    }
  };

  const signOut = async () => {
    try {
      const a = await api.storeSignOut(store);
      setAccount(a[store]);
      setStatus({ ok: true, text: `Signed out. Your ${info.name} games leave Shelf on the next sync.` });
    } catch (e) {
      setStatus({ ok: false, text: errorMessage(e) });
    }
  };

  const expired = storeState?.signInProblem ?? false;
  const updated = storeState?.listUpdatedAt;
  const expiredText =
    store === "battlenet"
      ? `Battle.net asks for your password again after about a day. Your games stay in Shelf and installed ones keep working; sign in only to pick up new games${updated ? ` (list last updated ${formatLastPlayed(updated).toLowerCase()})` : ""}.`
      : "Your sign-in expired. Sign in again to keep your games up to date.";

  return (
    <section className="card">
      <header className="card-head">
        <span className="card-icon">
          <StoreIcon store={store} size={20} />
        </span>
        <div>
          <h2>{info.name}</h2>
          <p className="muted">
            {account && expired ? "Sign-in expired" : account ? `Signed in${account !== "Signed in" ? ` as ${account}` : ""}` : "Not signed in"}
          </p>
        </div>
      </header>
      <div className="signin-row">
        <p className="muted small">{account && expired ? expiredText : account ? info.signedIn : info.signedOut}</p>
        {account && expired ? (
          <div className="row">
            <button className="btn ghost" onClick={signOut} disabled={busy}>
              Sign out
            </button>
            <button className="btn primary" onClick={signIn} disabled={busy}>
              {busy ? "Waiting for sign-in…" : "Sign in to refresh"}
            </button>
          </div>
        ) : account ? (
          <button className="btn ghost" onClick={signOut} disabled={busy}>
            Sign out
          </button>
        ) : (
          <button className="btn primary" onClick={signIn} disabled={busy || account === undefined}>
            {busy ? "Waiting for sign-in…" : `Sign in to ${info.name}`}
          </button>
        )}
      </div>
      {status && <p className={status.ok ? "ok" : "error"}>{status.text}</p>}
    </section>
  );
}
