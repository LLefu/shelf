import QRCode from "qrcode";
import { useCallback, useEffect, useRef, useState } from "react";
import { api, errorMessage } from "../api";
import type { Guard, LoginSession } from "../types";
import { Icon } from "./Icon";
import { StoreIcon } from "./StoreIcon";

interface Props {
  onClose: () => void;
  onSignedIn: () => void;
}

type Tab = "qr" | "password";

/**
 * Steam sign-in inside Shelf, through Steam's own authentication API:
 * scan a QR code with the Steam app, or use username + password (+ Steam Guard).
 */
export function SteamLoginDialog({ onClose, onSignedIn }: Props) {
  const [tab, setTab] = useState<Tab>("qr");
  const [session, setSession] = useState<LoginSession | null>(null);
  const [qr, setQr] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [account, setAccount] = useState("");
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const pollTimer = useRef<number | null>(null);
  const closed = useRef(false);

  const stopPolling = () => {
    if (pollTimer.current !== null) window.clearTimeout(pollTimer.current);
    pollTimer.current = null;
  };

  // Poll Steam until the sign-in is confirmed (QR scanned, code accepted or approved in the app).
  const poll = useCallback(
    (s: LoginSession) => {
      stopPolling();
      pollTimer.current = window.setTimeout(async () => {
        if (closed.current) return;
        try {
          const r = await api.steamLoginPoll(s.clientId, s.requestId);
          if (closed.current) return;
          if (r.status === "done") {
            onSignedIn();
            return;
          }
          if (r.challenge_url) setQr(await QRCode.toDataURL(r.challenge_url, { margin: 1, width: 220 }));
          poll(s);
        } catch (e) {
          if (!closed.current) setError(errorMessage(e));
        }
      }, s.intervalMs);
    },
    [onSignedIn],
  );

  const startQr = useCallback(async () => {
    setError(null);
    setQr(null);
    try {
      const s = await api.steamLoginQr();
      setSession(s);
      if (s.challengeUrl) setQr(await QRCode.toDataURL(s.challengeUrl, { margin: 1, width: 220 }));
      poll(s);
    } catch (e) {
      setError(errorMessage(e));
    }
  }, [poll]);

  useEffect(() => {
    closed.current = false;
    if (tab === "qr") startQr();
    else {
      stopPolling();
      setSession(null);
    }
    return stopPolling;
  }, [tab, startQr]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && close();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const close = () => {
    closed.current = true;
    stopPolling();
    onClose();
  };

  const signInWithPassword = async () => {
    setBusy(true);
    setError(null);
    try {
      const s = await api.steamLoginPassword(account, password);
      setPassword("");
      setSession(s);
      // Keep polling even while a code is asked for: approving in the Steam app also completes it.
      poll(s);
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const submitCode = async () => {
    if (!session?.steamId) return;
    setBusy(true);
    setError(null);
    try {
      await api.steamLoginCode(session.clientId, session.steamId, code, codeGuard(session.guards)!);
      poll({ ...session, intervalMs: 500 });
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const pwStage = tab === "password" && session ? (needsCode(session.guards) ? "code" : "approve") : "form";

  return (
    <div className="backdrop" onMouseDown={(e) => e.target === e.currentTarget && close()}>
      <div className="dialog login">
        <header>
          <h2 className="login-title">
            <StoreIcon store="steam" size={20} /> Sign in to Steam
          </h2>
          <button type="button" className="icon-btn" onClick={close} title="Close">
            <Icon name="close" />
          </button>
        </header>

        <div className="login-tabs segmented">
          <button className={tab === "qr" ? "on" : ""} onClick={() => setTab("qr")}>
            QR code
          </button>
          <button className={tab === "password" ? "on" : ""} onClick={() => setTab("password")}>
            Password
          </button>
        </div>

        <div className="login-body">
          {tab === "qr" ? (
            <>
              <div className="qr-box">{qr ? <img src={qr} alt="Steam sign-in QR code" /> : <span className="spinner" />}</div>
              <p className="muted small center">
                Open the <b>Steam app</b> on your phone, tap the shield icon (Steam Guard) and scan this code.
              </p>
            </>
          ) : pwStage === "form" ? (
            <form
              className="dialog-fields"
              onSubmit={(e) => {
                e.preventDefault();
                signInWithPassword();
              }}
            >
              <label>
                Steam username
                <input value={account} onChange={(e) => setAccount(e.target.value)} autoFocus autoComplete="username" spellCheck={false} />
              </label>
              <label>
                Password
                <input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="current-password" />
              </label>
              <p className="hint">
                Your password is encrypted and sent straight to Steam. Shelf never stores it.
              </p>
              <button className="btn primary" type="submit" disabled={busy || !account.trim() || !password}>
                {busy ? "Signing in…" : "Sign in"}
              </button>
            </form>
          ) : pwStage === "code" ? (
            <form
              className="dialog-fields"
              onSubmit={(e) => {
                e.preventDefault();
                submitCode();
              }}
            >
              <label>
                {codeGuard(session!.guards) === "email_code"
                  ? `Steam Guard code sent to your email${session!.guardHint ? ` (${session!.guardHint})` : ""}`
                  : "Steam Guard code from the Steam app"}
                <input
                  className="code-input"
                  value={code}
                  onChange={(e) => setCode(e.target.value.toUpperCase())}
                  autoFocus
                  maxLength={8}
                  spellCheck={false}
                />
              </label>
              {session!.guards.includes("device_confirmation") && (
                <p className="hint">Or just approve the sign-in in the Steam app.</p>
              )}
              <button className="btn primary" type="submit" disabled={busy || code.trim().length < 5}>
                {busy ? "Checking…" : "Confirm"}
              </button>
            </form>
          ) : (
            <div className="login-wait">
              <span className="spinner" />
              <p className="muted small center">
                {session!.guards.includes("email_confirmation")
                  ? "Confirm the sign-in from the email Steam sent you."
                  : session!.guards.includes("device_confirmation")
                    ? "Approve the sign-in in the Steam app on your phone."
                    : "Signing in…"}
              </p>
            </div>
          )}
          {error && (
            <p className="error center">
              {error}{" "}
              {tab === "qr" && (
                <a href="#" onClick={(e) => (e.preventDefault(), startQr())}>
                  New code
                </a>
              )}
            </p>
          )}
        </div>
      </div>
    </div>
  );
}

const needsCode = (guards: Guard[]) => codeGuard(guards) !== null;

/** The code type to ask for, if the sign-in needs one (device code preferred over email). */
function codeGuard(guards: Guard[]): Guard | null {
  if (guards.includes("device_code")) return "device_code";
  if (guards.includes("email_code")) return "email_code";
  return null;
}
