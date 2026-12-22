import type { WorkflowStep } from "./workflowTypes";

/** A step that goes back on failure, drawn as an arrow beside the steps. */
export interface Loop {
  from: number;
  to: number;
  max: number;
  side: "right" | "left";
  /** 0 is next to the steps; a loop's lane is outside every loop it encloses. */
  lane: number;
  /** Among the loops that arrive at `to` on its side, 0 arrives highest. */
  arrival: number;
}

/** Where a loop's ends sit, in steps: it leaves its step in the card's upper part and arrives in
 * the lower part, longer loops above shorter ones, so a loop never crosses one it encloses. */
const range = (from: number, to: number): [number, number] => [to + 0.6 - (from - to) / 1000, from + 0.3];

const encloses = ([a0, a1]: [number, number], [b0, b1]: [number, number]) => a0 <= b0 && b1 <= a1;
const apart = ([a0, a1]: [number, number], [b0, b1]: [number, number]) => a1 < b0 || b1 < a0;

/** Lays out the loops so they don't cross: a loop that only partly overlaps a loop on the right
 * goes on the left. */
export function layoutLoops(steps: WorkflowStep[]): Loop[] {
  const loops = steps
    .flatMap((s, from) => (s.kind !== "waitForMe" && s.onFailure.kind === "backTo" ? [{ from, to: s.onFailure.step - 1, max: s.onFailure.max }] : []))
    .sort((a, b) => a.from - a.to - (b.from - b.to));
  const placed: (Loop & { r: [number, number] })[] = [];
  for (const loop of loops) {
    const r = range(loop.from, loop.to);
    const fits = (side: Loop["side"]) => placed.every((p) => p.side !== side || encloses(r, p.r) || apart(r, p.r));
    const side = fits("right") || !fits("left") ? "right" : "left";
    const inside = placed.filter((p) => p.side === side && encloses(r, p.r));
    const lane = Math.max(-1, ...inside.map((p) => p.lane)) + 1;
    placed.push({ ...loop, side, lane, arrival: 0, r });
  }
  return placed.map(({ r: _r, ...loop }) => ({
    ...loop,
    arrival: placed.filter((p) => p.side === loop.side && p.to === loop.to && p.from - p.to > loop.from - loop.to).length,
  }));
}
