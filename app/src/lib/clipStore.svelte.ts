import { SvelteSet } from "svelte/reactivity";
import { clipSeconds, type Clip, type Range } from "./api";

/** Paths of the clips ticked in the list, to act on together. */
export const selected = new SvelteSet<string>();

/** While on, clicking a clip ticks it instead of opening it. */
export const picking = $state({ on: false });

/** What dragging a clip carries: every selected clip when it's one of them, else just itself. */
export const dragged = (path: string) => (picking.on && selected.has(path) ? [...selected] : [path]);

export function togglePicked(path: string) {
  if (selected.has(path)) selected.delete(path);
  else selected.add(path);
}

export type ClipView = "large" | "small" | "list" | "details";

const VIEW_KEY = "crystoleum.clipView";
const views: ClipView[] = ["large", "small", "list", "details"];

/** The layout the clips were last shown in. */
export function savedView(): ClipView {
  const stored = localStorage.getItem(VIEW_KEY) as ClipView | null;
  return stored && views.includes(stored) ? stored : "small";
}

export function saveView(view: ClipView) {
  localStorage.setItem(VIEW_KEY, view);
}

export type ClipFilter = "all" | "favourites" | "replays" | "recordings" | "shared";
export type ClipMedia = "all" | "videos" | "screenshots";

/** What the clips page is narrowed to. Kept here so it survives a visit to another page. */
export const narrowing = $state<{ media: ClipMedia; show: ClipFilter; game: string }>({
  media: "all",
  show: "all",
  game: "",
});

/** The clip the share dialog is open for, and the parts of it kept in the player, if any. */
export const share = $state<{ clip: Clip | null; keep: Range[] | null }>({ clip: null, keep: null });

export function openShare(clip: Clip, keep: Range[] | null = null) {
  share.keep = keep;
  share.clip = clip;
}

/** The clip open in the player. */
export const player = $state<{ clip: Clip | null }>({ clip: null });

/** Clip lengths in seconds by path, filled in as they're looked up. */
export const durations = $state<Record<string, number>>({});
const requested = new Set<string>();

export function loadDuration(clip: Clip) {
  if (clip.kind === "screenshot") return;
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

const kinds = { replay: "Replay", recording: "Recording", screenshot: "Screenshot", shared: "Shared" } as const;
export const kindOf = (clip: Clip) => kinds[clip.kind];

/** `version` is bumped whenever a clip is renamed or deleted, so lists reload. */
export const library = $state<{ version: number; failure: string | null; notice: string | null }>({
  version: 0,
  failure: null,
  notice: null,
});

/** The clip the rename dialog is open for. */
export const rename = $state<{ clip: Clip | null }>({ clip: null });

/** The clips the export dialog is open for. */
export const exporting = $state<{ clips: Clip[] }>({ clips: [] });

/** The clips the compress dialog is open for. */
export const compress = $state<{ clips: Clip[] }>({ clips: [] });
