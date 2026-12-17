import { useEffect, useState } from "react";
import { api } from "../api";
import type { Dlc, Game } from "../types";
import { Icon } from "./Icon";

/**
 * The game's DLC on Steam, compact: a small capsule and the name per row, owned ones first with a
 * check, in a box of fixed height that scrolls when there's a lot. Each opens its store page in
 * Steam. Hidden for games that aren't on Steam or have no DLC.
 */
export function DlcSection({ game, onError }: { game: Game; onError: (e: unknown) => void }) {
  const onSteam = game.sources.some((s) => s.store === "steam" && !s.variant);
  const [dlc, setDlc] = useState<Dlc[] | null>(null);

  useEffect(() => {
    setDlc(null);
    if (!onSteam) return;
    let live = true;
    api
      .gameDlc(game.id)
      .then((d) => live && setDlc(d))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [game.id, onSteam]);

  // No skeleton: most games have no DLC, so the section only appears once there is some.
  if (!dlc || dlc.length === 0) return null;

  const ownershipKnown = dlc.some((d) => d.owned !== null);
  const owned = dlc.filter((d) => d.owned).length;

  return (
    <section className="detail-section dlc-section">
      <h2 className="with-count">
        DLC
        <span className="section-count">
          {ownershipKnown ? (owned === dlc.length ? `All ${dlc.length} owned` : `${owned} of ${dlc.length} owned`) : dlc.length}
        </span>
      </h2>
      <div className="dlc-list">
        {dlc.map((d) => (
          <button
            key={d.appid}
            className={`dlc${d.owned === false ? " not-owned" : ""}`}
            onClick={() => api.openSteamStorePage(d.appid).catch(onError)}
            title={`Open ${d.kind ? `${d.name} (${d.kind})` : d.name} in Steam`}
          >
            <DlcImage dlc={d} />
            <span className="dlc-name">
              {d.name}
              {d.kind && <span className="dlc-kind"> · {d.kind}</span>}
            </span>
            <span className="dlc-open">
              <Icon name="external" size={11} />
            </span>
            {d.owned && (
              <span className="dlc-owned" title="Owned">
                <Icon name="check" size={14} />
              </span>
            )}
          </button>
        ))}
      </div>
    </section>
  );
}

function DlcImage({ dlc }: { dlc: Dlc }) {
  const [failed, setFailed] = useState(false);
  if (!dlc.imageUrl || failed) return <span className="dlc-image placeholder" />;
  return <img className="dlc-image" src={dlc.imageUrl} alt="" draggable={false} loading="lazy" onError={() => setFailed(true)} />;
}
