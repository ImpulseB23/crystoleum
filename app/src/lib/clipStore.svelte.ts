import { clipSeconds, type Clip } from "./api";

export type ClipView = "large" | "small" | "list" | "details";

const VIEW_KEY = "iterum.clipView";
const views: ClipView[] = ["large", "small", "list", "details"];

/** The layout the clips were last shown in. */
export function savedView(): ClipView {
  const stored = localStorage.getItem(VIEW_KEY) as ClipView | null;
  return stored && views.includes(stored) ? stored : "small";
}

export function saveView(view: ClipView) {
  localStorage.setItem(VIEW_KEY, view);
}

/** The clip the share dialog is open for. */
export const share = $state<{ clip: Clip | null }>({ clip: null });

/** Clip lengths in seconds by path, filled in as they're looked up. */
export const durations = $state<Record<string, number>>({});
const requested = new Set<string>();

export function loadDuration(clip: Clip) {
  const key = `${clip.path}:${clip.modified}`;
  if (requested.has(key)) return;
  requested.add(key);
  clipSeconds(clip.path).then(
    (seconds) => (durations[clip.path] = seconds),
    () => requested.delete(key),
  );
}

/** Runs `load` once, the first time `node` scrolls near the viewport. */
export function whenVisible(node: HTMLElement, load: () => void) {
  const observer = new IntersectionObserver(
    (entries) => {
      if (!entries.some((entry) => entry.isIntersecting)) return;
      observer.disconnect();
      load();
    },
    { rootMargin: "200px" },
  );
  observer.observe(node);
  return () => observer.disconnect();
}

export const isRecording = (clip: Clip) => clip.name.includes("Recording");
export const kindOf = (clip: Clip) => (isRecording(clip) ? "Recording" : "Replay");
