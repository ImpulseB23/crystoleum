import CopyIcon from "@lucide/svelte/icons/copy";
import ExportIcon from "@lucide/svelte/icons/folder-output";
import FolderIcon from "@lucide/svelte/icons/folder-open";
import RenameIcon from "@lucide/svelte/icons/pencil";
import OpenIcon from "@lucide/svelte/icons/play";
import ShareIcon from "@lucide/svelte/icons/share-2";
import CompressIcon from "@lucide/svelte/icons/shrink";
import DeleteIcon from "@lucide/svelte/icons/trash";
import RecoverIcon from "@lucide/svelte/icons/volume-2";
import { copyClip, deleteClip, exportTracks, recoverAudio, revealClip, type Clip } from "./api";
import { compress, library, openShare, player, rename } from "./clipStore.svelte";
import type { MenuEntry } from "./menu.svelte";

async function report(work: Promise<unknown>, notice?: string) {
  try {
    await work;
    if (notice) library.notice = notice;
  } catch (error) {
    library.failure = String(error);
  }
}

export const copy = (clip: Clip) => report(copyClip(clip.path), "Copied to clipboard");

const recover = (clip: Clip) =>
  report(
    recoverAudio(clip.path).then(() => library.version++),
    "Audio recovered",
  );

const exportFiles = (clip: Clip) => report(exportTracks(clip.path).then(revealClip), "Exported to Downloads");

const remove = (clip: Clip) => report(deleteClip(clip.path).then(() => library.version++));

/** What can be done with a clip in the list. */
export function clipMenu(clip: Clip): MenuEntry[] {
  const video = clip.kind !== "screenshot";
  const items: MenuEntry[] = [{ label: "Open", icon: OpenIcon, action: () => (player.clip = clip) }];
  if (video) items.push({ label: "Share", icon: ShareIcon, action: () => openShare(clip) });
  items.push({ label: "Copy", icon: CopyIcon, action: () => copy(clip) }, "separator");
  if (clip.keptUntil) items.push({ label: "Recover audio", icon: RecoverIcon, action: () => recover(clip) });
  items.push({ label: "Rename", icon: RenameIcon, action: () => (rename.clip = clip) });
  if (video) items.push({ label: "Compress", icon: CompressIcon, action: () => (compress.clips = [clip]) });
  if (clip.tracks.length) items.push({ label: "Export tracks", icon: ExportIcon, action: () => exportFiles(clip) });
  items.push(
    { label: "Show in folder", icon: FolderIcon, action: () => revealClip(clip.path) },
    "separator",
    { label: "Delete", icon: DeleteIcon, action: () => remove(clip) },
  );
  return items;
}
