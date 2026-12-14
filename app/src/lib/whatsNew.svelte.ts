import { getVersion } from "@tauri-apps/api/app";
import { notesSince, type ReleaseNote } from "./releaseNotes";

const LAST_VERSION_KEY = "crystoleum.lastVersion";

/** The patch notes on screen, if any. */
export const whatsNew = $state<{ note: ReleaseNote | null }>({ note: null });

/**
 * Opens the patch notes the first time a new version runs. Versions before 0.8.1 recorded
 * nothing, so `returning` tells a first install, which has nothing to announce, from
 * someone who was already set up.
 */
export async function announceUpdate(returning: boolean) {
  const last = localStorage.getItem(LAST_VERSION_KEY);
  const current = await getVersion();
  if (last !== current && (last !== null || returning)) whatsNew.note = notesSince(last ?? "0.0.0", current) ?? null;
  localStorage.setItem(LAST_VERSION_KEY, current);
}
