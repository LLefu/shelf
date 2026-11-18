import { siBattledotnet, siEa, siEpicgames, siGogdotcom, siSteam, siUbisoft } from "simple-icons";
import { STORES } from "../stores";
import type { StoreId } from "../types";

// Store logos from Simple Icons (CC0). "manual" games get a generic desktop icon.
const PATHS: Record<StoreId, string> = {
  steam: siSteam.path,
  gog: siGogdotcom.path,
  epic: siEpicgames.path,
  ubisoft: siUbisoft.path,
  battlenet: siBattledotnet.path,
  ea: siEa.path,
  manual:
    "M3 4.5A1.5 1.5 0 0 1 4.5 3h15A1.5 1.5 0 0 1 21 4.5v11a1.5 1.5 0 0 1-1.5 1.5H14v2h2.5a1 1 0 1 1 0 2h-9a1 1 0 1 1 0-2H10v-2H4.5A1.5 1.5 0 0 1 3 15.5Zm2 .5v10h14V5Z",
};

export function StoreIcon({ store, size = 14 }: { store: StoreId; size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="currentColor" aria-label={STORES[store].name} role="img" style={{ display: "block" }}>
      <title>{STORES[store].name}</title>
      <path d={PATHS[store]} />
    </svg>
  );
}
