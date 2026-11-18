import { openUrl } from "@tauri-apps/plugin-opener";
import { ask } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import { api, errorMessage } from "../api";
import { Icon } from "./Icon";
import { SteamLoginDialog } from "./SteamLoginDialog";
import { StoreIcon } from "./StoreIcon";
import type { SteamSettings } from "../types";

interface Props {
  syncing: boolean;
  onSync: () => Promise<void>;
}

export function SettingsPage({ syncing, onSync }: Props) {
  const [steam, setSteam] = useState<SteamSettings | null>(null);
  const [apiKey, setApiKey] = useState("");
  const [steamId, setSteamId] = useState("");
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<{ ok: boolean; text: string } | null>(null);
  const [signingIn, setSigningIn] = useState(false);
  const [closeToTray, setCloseToTray] = useState(true);

  useEffect(() => {
    api
      .getSteamSettings()
      .then((s) => {
        setSteam(s);
        setSteamId(s.steamId ?? "");
      })
      .catch((e) => setStatus({ ok: false, text: errorMessage(e) }));
    api
      .getSettings()
      .then((s) => setCloseToTray(s.closeToTray !== "false"))
      .catch(() => {});
  }, []);

  const save = async () => {
    setBusy(true);
    setStatus(null);
    try {
      const s = await api.saveSteamSettings(apiKey.trim() || null, steamId);
      setSteam(s);
      setSteamId(s.steamId ?? "");
      setApiKey("");
      setStatus({ ok: true, text: "Connected. Syncing your Steam library…" });
      await onSync();
      setStatus({ ok: true, text: "Connected and synced." });
    } catch (e) {
      setStatus({ ok: false, text: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  const disconnect = async () => {
    const ok = await ask(
      "Disconnect your Steam account?\n\nThe API key is removed from Windows Credential Manager. Your Steam games stay in Shelf, and installed ones are still detected.",
      { title: "Disconnect Steam", kind: "warning", okLabel: "Disconnect" },
    );
    if (!ok) return;
    try {
      const s = await api.disconnectSteam();
      setSteam(s);
      setSteamId("");
      setStatus({ ok: true, text: "Disconnected." });
    } catch (e) {
      setStatus({ ok: false, text: errorMessage(e) });
    }
  };

  /** Called by the sign-in dialog once Steam confirmed the sign-in. */
  const onSignedIn = async () => {
    setSigningIn(false);
    setStatus({ ok: true, text: "Signed in. Syncing your Steam library…" });
    try {
      const s = await api.getSteamSettings();
      setSteam(s);
      setSteamId(s.steamId ?? "");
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

  const toggleCloseToTray = (on: boolean) => {
    setCloseToTray(on);
    api.setSetting("closeToTray", String(on)).catch((e) => setStatus({ ok: false, text: errorMessage(e) }));
  };

  const connected = !!(steam?.hasApiKey && steam.steamId);

  return (
    <div className="settings">
      {signingIn && <SteamLoginDialog onClose={() => setSigningIn(false)} onSignedIn={onSignedIn} />}
      <section className="card">
        <header className="card-head">
          <span className="card-icon"><StoreIcon store="steam" size={20} /></span>
          <div>
            <h2>Steam</h2>
            <p className="muted">
              {connected ? "Account connected" : "Not connected"} ·{" "}
              {steam?.steamInstalled ? "Steam is installed on this PC" : "Steam not found on this PC"}
            </p>
          </div>
        </header>

        <p className="muted small">
          Installed Steam games are always detected automatically. Connect your account to also see every game you own, and your
          playtime.
        </p>

        <form
          className="dialog-fields"
          onSubmit={(e) => {
            e.preventDefault();
            save();
          }}
        >
          <label>
            Web API key
            <input
              type="password"
              value={apiKey}
              onChange={(e) => setApiKey(e.target.value)}
              placeholder={steam?.hasApiKey ? "Saved. Leave empty to keep it" : "32-character key"}
              autoComplete="off"
              spellCheck={false}
            />
            <span className="hint">
              Get one at{" "}
              <a href="#" onClick={(e) => (e.preventDefault(), openUrl("https://steamcommunity.com/dev/apikey"))}>
                steamcommunity.com/dev/apikey
              </a>{" "}
              (any domain name works, e.g. <code>localhost</code>). It's stored in Windows Credential Manager.
            </span>
          </label>
          <label>
            SteamID64 or profile URL
            <input
              value={steamId}
              onChange={(e) => setSteamId(e.target.value)}
              placeholder="7656119… or steamcommunity.com/id/yourname"
              spellCheck={false}
            />
            <span className="hint">Your profile's "Game details" must be set to Public in Steam's privacy settings.</span>
          </label>

          {status && <p className={status.ok ? "ok" : "error"}>{status.text}</p>}

          <div className="row end">
            {connected && (
              <button type="button" className="btn ghost danger" onClick={disconnect} disabled={busy}>
                Disconnect
              </button>
            )}
            <button
              type="submit"
              className="btn primary"
              disabled={busy || !steamId.trim() || (!apiKey.trim() && !steam?.hasApiKey)}
            >
              {busy ? "Checking…" : connected ? "Save & sync" : "Connect"}
            </button>
          </div>
        </form>

        <div className="subsection">
          <div>
            <h3>Family library</h3>
            <p className="muted small">
              {steam?.signedIn
                ? "Signed in. Games shared with you through Steam Families show up with a family icon."
                : "Sign in to Steam to also see games shared with you through Steam Families. Scan a QR code with the Steam app, or use your password."}
            </p>
          </div>
          {steam?.signedIn ? (
            <button className="btn ghost" onClick={signOut} disabled={busy}>
              Sign out
            </button>
          ) : (
            <button className="btn" onClick={() => setSigningIn(true)} disabled={busy}>
              Sign in to Steam
            </button>
          )}
        </div>
      </section>

      <SgdbCard />

      <section className="card">
        <header className="card-head">
          <div>
            <h2>Library</h2>
            <p className="muted">Shelf syncs every store each time it starts.</p>
          </div>
        </header>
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
    </div>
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
