<script lang="ts">
  import { hint } from "./hints.svelte";
  import MoreIcon from "@lucide/svelte/icons/ellipsis";
  import ShareIcon from "@lucide/svelte/icons/share-2";
  import CopyIcon from "@lucide/svelte/icons/copy";
  import type { Clip } from "./api";
  import { clipMenu, copy } from "./clipMenu";
  import { openShare } from "./clipStore.svelte";
  import { openMenuAt } from "./menu.svelte";

  interface Props {
    clip: Clip;
    /** Sits on top of a thumbnail instead of in a row of text. */
    overlay?: boolean;
  }
  let { clip, overlay = false }: Props = $props();

  function more(event: MouseEvent) {
    const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
    openMenuAt(box.left, box.bottom + 4, clipMenu(clip));
  }
</script>

<div class="actions" class:overlay>
  {#if clip.kind === "screenshot"}
    <button aria-label="Copy" {@attach hint("Copy")} onclick={() => copy(clip)}><CopyIcon size={15} /></button>
  {:else}
    <button aria-label="Share" {@attach hint("Share")} onclick={() => openShare(clip)}><ShareIcon size={15} /></button>
  {/if}
  <button aria-label="More" {@attach hint("More")} aria-haspopup="menu" onclick={more}><MoreIcon size={15} /></button>
</div>

<style>
  .actions {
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
  .actions > button:hover {
    color: var(--bone);
  }
  .overlay > button {
    background: rgb(23 19 28 / 0.85);
    color: var(--bone);
  }
  .overlay > button:hover {
    color: var(--amber);
  }
</style>
