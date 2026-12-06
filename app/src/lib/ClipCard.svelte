<script lang="ts">
  import { clipThumbnail, clock, fileSize, openClip, revealClip, type Clip } from "./api";
  import { durations, kindOf, loadDuration, share, whenVisible } from "./clipStore.svelte";

  interface Props {
    clip: Clip;
    /** A row with a small picture instead of a card. */
    row?: boolean;
  }
  let { clip, row = false }: Props = $props();

  let element: HTMLElement;
  let thumbnail = $state<string | null>(null);

  const time = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });
  const kind = $derived(kindOf(clip));
  const seconds = $derived(durations[clip.path]);

  $effect(() => {
    const current = clip;
    return whenVisible(element, () => {
      clipThumbnail(current).then((url) => (thumbnail = url), () => {});
      loadDuration(current);
    });
  });
</script>

<article bind:this={element} class:row>
  <button
    class="frame"
    onclick={() => openClip(clip.path)}
    aria-label="Play {kind.toLowerCase()} from {time.format(clip.modified)}"
  >
    {#if thumbnail}
      <img src={thumbnail} alt="" draggable="false" />
    {/if}
    {#if seconds !== undefined && !row}
      <span class="length numeric">{clock(seconds)}</span>
    {/if}
  </button>
  <div class="meta">
    <span class="when numeric">{time.format(clip.modified)}</span>
    <span class="kind">{kind}</span>
    {#if row}
      <span class="duration numeric">{seconds === undefined ? "" : clock(seconds)}</span>
    {/if}
    <span class="size numeric">{fileSize(clip.bytes)}</span>
  </div>
  <div class="actions">
    <button onclick={() => (share.clip = clip)}>Share</button>
    <button onclick={() => revealClip(clip.path)}>Show in folder</button>
  </div>
</article>

<style>
  article {
    position: relative;
    min-width: 0;
  }

  .frame {
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: 16 / 9;
    padding: 0;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--surface);
    overflow: hidden;
  }
  .frame:hover {
    border-color: var(--amber);
  }
  img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .length {
    position: absolute;
    right: 6px;
    bottom: 6px;
    padding: 0.05rem 0.4rem;
    border-radius: 4px;
    background: rgb(23 19 28 / 0.85);
    font-size: var(--step--1);
  }

  .meta {
    display: flex;
    align-items: baseline;
    gap: 0.5rem;
    padding-top: 0.45rem;
  }
  .when {
    font-weight: 600;
  }
  .kind,
  .size,
  .duration {
    color: var(--dim);
    font-size: var(--step--1);
  }
  .size {
    margin-left: auto;
  }

  .actions {
    position: absolute;
    top: 6px;
    left: 6px;
    display: flex;
    gap: 4px;
    opacity: 0;
  }
  .actions button {
    padding: 0.2rem 0.5rem;
    border: 0;
    border-radius: 4px;
    background: rgb(23 19 28 / 0.85);
    font-size: var(--step--1);
  }
  .actions button:hover {
    color: var(--amber);
  }
  article:hover .actions,
  .actions:focus-within {
    opacity: 1;
  }

  /* List layout: one line per clip. */
  .row {
    display: flex;
    align-items: center;
    gap: 0.9rem;
    padding: 0.35rem 0;
    border-bottom: 1px solid var(--line);
  }
  .row .frame {
    flex: none;
    width: 72px;
    border-radius: 4px;
  }
  .row .meta {
    flex: 1;
    display: grid;
    grid-template-columns: 4rem 6rem 4rem 1fr;
    gap: 1rem;
    padding: 0;
  }
  .row .size {
    margin: 0;
  }
  .row .actions {
    position: static;
  }
  .row .actions button {
    background: transparent;
    color: var(--dim);
  }
  .row .actions button:hover {
    color: var(--bone);
  }
</style>
