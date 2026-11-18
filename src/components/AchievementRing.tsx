import type { Achievements } from "../types";

const SIZE = 34;
const STROKE = 3;
const R = (SIZE - STROKE) / 2;
const CIRC = 2 * Math.PI * R;

/** Circular progress of unlocked achievements, with the unlocked count in the middle. */
export function AchievementRing({ achievements }: { achievements: Achievements }) {
  const { unlocked, total } = achievements;
  const progress = total > 0 ? unlocked / total : 0;
  const complete = unlocked >= total;
  return (
    <div className={`ach-ring${complete ? " complete" : ""}`} aria-label={`${unlocked} of ${total} achievements`}>
      <svg width={SIZE} height={SIZE} viewBox={`0 0 ${SIZE} ${SIZE}`} aria-hidden>
        <circle className="ach-track" cx={SIZE / 2} cy={SIZE / 2} r={R} strokeWidth={STROKE} fill="none" />
        <circle
          className="ach-progress"
          cx={SIZE / 2}
          cy={SIZE / 2}
          r={R}
          strokeWidth={STROKE}
          fill="none"
          strokeLinecap="round"
          strokeDasharray={CIRC}
          strokeDashoffset={CIRC * (1 - progress)}
          transform={`rotate(-90 ${SIZE / 2} ${SIZE / 2})`}
        />
      </svg>
      <span className="ach-count">{unlocked}</span>
    </div>
  );
}
