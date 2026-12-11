/** Replay lengths the knob and the settings list offer, in seconds. */
export const replayLengths = [15, 20, 30, 45, 60, 75, 90, 120, 150, 180, 240, 300, 360, 420, 480, 600, 720, 900, 1200];

/** 125 -> "2:05". Whole seconds passed, the way players count: 60.7 is still "1:00". */
export function clock(seconds: number): string {
  // A length that should be whole can come out a hair under it.
  const s = Math.max(0, Math.floor(seconds + 0.001));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}
