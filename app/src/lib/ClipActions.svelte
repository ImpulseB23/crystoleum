<script lang="ts">
  import MoreIcon from "@lucide/svelte/icons/ellipsis";
  import FolderIcon from "@lucide/svelte/icons/folder-open";
  import RenameIcon from "@lucide/svelte/icons/pencil";
  import ShareIcon from "@lucide/svelte/icons/share-2";
  import DeleteIcon from "@lucide/svelte/icons/trash";
  import CompressIcon from "@lucide/svelte/icons/shrink";
  import CopyIcon from "@lucide/svelte/icons/copy";
  import RecoverIcon from "@lucide/svelte/icons/volume-2";
  import { copyClip, deleteClip, recoverAudio, revealClip, timeLeft, type Clip } from "./api";
  import { compress, library, openShare, rename } from "./clipStore.svelte";

  interface Props {
    clip: Clip;
    /** Sits on top of a thumbnail instead of in a row of text. */
    overlay?: boolean;
    /** The menu is showing. A right-click on the clip opens it from outside. */
    open?: boolean;
  }
  let { clip, overlay = false, open = $bindable(false) }: Props = $props();

  let root: HTMLElement;

  function pick(action: () => void) {
    open = false;
    action();
  }

  // A screenshot has nothing to compress or cut: sharing it is copying it.
  async function copy() {
    try {
      await copyClip(clip.path);
      library.notice = "Copied to clipboard";
    } catch (error) {
      library.failure = String(error);
    }
  }

  async function recover() {
    try {
      await recoverAudio(clip.path);
      library.notice = "Audio recovered";
      library.version++;
    } catch (error) {
      library.failure = String(error);
    }
  }

  async function remove() {
    try {
      await deleteClip(clip.path);
      library.version++;
    } catch (error) {
      library.failure = String(error);
    }
  }
</script>

<svelte:window
  onpointerdown={(event) => {
    if (open && !root.contains(event.target as Node)) open = false;
  }}
  onkeydown={(event) => {
    if (event.key === "Escape") open = false;
  }}
/>

<div class="actions" class:overlay class:open bind:this={root}>
  {#if clip.kind === "screenshot"}
    <button aria-label="Copy" title="Copy" onclick={copy}><CopyIcon size={15} /></button>
  {:else}
    <button aria-label="Share" title="Share" onclick={() => openShare(clip)}><ShareIcon size={15} /></button>
  {/if}
  <button aria-label="More" title="More" aria-haspopup="menu" aria-expanded={open} onclick={() => (open = !open)}>
    <MoreIcon size={15} />
  </button>
  {#if open}
    <div class="menu" role="menu">
      {#if clip.keptUntil}
        <button role="menuitem" title="{timeLeft(clip.keptUntil)} left" onclick={() => pick(recover)}>
          <RecoverIcon size={14} />Recover audio
        </button>
      {/if}
      <button role="menuitem" onclick={() => pick(() => (rename.clip = clip))}><RenameIcon size={14} />Rename</button>
      {#if clip.kind !== "screenshot"}
        <button role="menuitem" onclick={() => pick(() => (compress.clips = [clip]))}><CompressIcon size={14} />Compress</button>
      {/if}
      <button role="menuitem" onclick={() => pick(() => revealClip(clip.path))}><FolderIcon size={14} />Show in folder</button>
      <button role="menuitem" onclick={() => pick(remove)}><DeleteIcon size={14} />Delete</button>
    </div>
  {/if}
</div>

<style>
  .actions {
    position: relative;
    display: flex;
    gap: 4px;
  }
  .actions > button {
    display: flex;
    padding: 0.35rem 0.45rem;
    border: 0;
    border-radius: 4px;
    background: transparent;
    color: var(--dim);
    font-size: var(--step--1);
  }
  .actions > button:hover,
  .actions > button[aria-expanded="true"] {
    color: var(--bone);
  }
  .overlay > button {
    background: rgb(23 19 28 / 0.85);
    color: var(--bone);
  }
  .overlay > button:hover {
    color: var(--amber);
  }

  .menu {
    position: absolute;
    top: calc(100% + 4px);
    left: 0;
    z-index: 5;
    display: flex;
    flex-direction: column;
    min-width: 9rem;
    padding: 4px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--raised);
    box-shadow: 0 8px 24px rgb(0 0 0 / 0.45);
  }
  .menu button {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.4rem 0.6rem;
    border: 0;
    border-radius: 5px;
    background: transparent;
    text-align: left;
    font-size: var(--step--1);
    white-space: nowrap;
  }
  .menu button:hover {
    background: var(--line);
  }
</style>
