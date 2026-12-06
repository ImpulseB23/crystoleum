<script lang="ts">
  import { deleteClip, revealClip, type Clip } from "./api";
  import { library, rename, share } from "./clipStore.svelte";

  interface Props {
    clip: Clip;
    /** Sits on top of a thumbnail instead of in a row of text. */
    overlay?: boolean;
  }
  let { clip, overlay = false }: Props = $props();

  let open = $state(false);
  let root: HTMLElement;

  function pick(action: () => void) {
    open = false;
    action();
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
  <button onclick={() => (share.clip = clip)}>Share</button>
  <button aria-haspopup="menu" aria-expanded={open} onclick={() => (open = !open)}>More</button>
  {#if open}
    <div class="menu" role="menu">
      <button role="menuitem" onclick={() => pick(() => (rename.clip = clip))}>Rename</button>
      <button role="menuitem" onclick={() => pick(() => revealClip(clip.path))}>Show in folder</button>
      <button role="menuitem" onclick={() => pick(remove)}>Delete</button>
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
    padding: 0.2rem 0.5rem;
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
