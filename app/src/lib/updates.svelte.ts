import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

type Status = "idle" | "checking" | "none" | "downloading" | "ready" | "error";
interface Updates {
  status: Status;
  version: string;
  progress: number;
  error: string;
}

/** Where the app is with updating itself. `ready` means a new version is downloaded and waiting. */
export const updates = $state<Updates>({ status: "idle", version: "", progress: 0, error: "" });

export const checkForUpdate = () => invoke<void>("check_for_update");

/** Installs the downloaded version. The app closes and comes back as the new one. */
export async function installUpdate() {
  try {
    await invoke<void>("install_update");
  } catch (error) {
    updates.status = "error";
    updates.error = String(error);
  }
}

/** Follows the app's own update checks, which run whether or not a window is open. */
export function watchUpdates() {
  const stop = listen<Updates>("updates", (event) => Object.assign(updates, event.payload));
  invoke<Updates>("update_status").then((status) => Object.assign(updates, status));
  return () => void stop.then((unlisten) => unlisten());
}
