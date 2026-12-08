import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";

type Status = "idle" | "checking" | "none" | "downloading" | "ready" | "error";

/** Where the app is with updating itself. `ready` means a new version is downloaded and waiting. */
export const updates = $state({ status: "idle" as Status, version: "", progress: 0, error: "" });

let found: Update | null = null;
let lastCheck = 0;

/** Looks for a newer version and, if there is one, downloads it in the background. */
export async function checkForUpdate() {
  if (["checking", "downloading", "ready"].includes(updates.status)) return;
  updates.status = "checking";
  updates.error = "";
  lastCheck = Date.now();
  try {
    found = await check({ timeout: 10_000 });
    if (!found) {
      updates.status = "none";
      return;
    }
    updates.version = found.version;
    updates.progress = 0;
    updates.status = "downloading";
    let total = 0;
    let done = 0;
    await found.download((event) => {
      if (event.event === "Started") total = event.data.contentLength ?? 0;
      else if (event.event === "Progress") {
        done += event.data.chunkLength;
        updates.progress = total ? done / total : 0;
      }
    });
    updates.status = "ready";
  } catch (error) {
    updates.status = "error";
    updates.error = String(error);
  }
}

/** Installs the downloaded version and starts it. The app closes while that happens. */
export async function installUpdate() {
  if (!found || updates.status !== "ready") return;
  try {
    await found.install();
    await relaunch();
  } catch (error) {
    updates.status = "error";
    updates.error = String(error);
  }
}

/** Checks now, every half hour, and when the window is looked at again after a while. */
export function scheduleUpdateChecks() {
  checkForUpdate();
  const timer = setInterval(checkForUpdate, 30 * 60_000);
  const focused = () => {
    if (Date.now() - lastCheck > 5 * 60_000) checkForUpdate();
  };
  window.addEventListener("focus", focused);
  return () => {
    clearInterval(timer);
    window.removeEventListener("focus", focused);
  };
}
