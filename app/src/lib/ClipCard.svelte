<script lang="ts">
  import ClipActions from "./ClipActions.svelte";
  import { clipThumbnail, clock, fileSize, openClip, type Clip } from "./api";
  import { durations, kindOf, loadDuration, whenVisible } from "./clipStore.svelte";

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
    <span class="kind" title={clip.game}>{clip.game ?? kind}</span>
    {#if row}
      <span class="duration numeric">{seconds === undefined ? "" : clock(seconds)}</span>
    {/if}
    <span class="size numeric">{fileSize(clip.bytes)}</span>
  </div>
  <div class="tools"><ClipActions {clip} overlay={!row} /></div>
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
  .kind {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .when,
  .size {
    flex: none;
  }
  .size {
    margin-left: auto;
  }

  .tools {
    position: absolute;
    top: 6px;
    left: 6px;
    opacity: 0;
  }
  article:hover .tools,
  .tools:focus-within,
  .tools:has(:global([aria-expanded="true"])) {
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
    grid-template-columns: 4rem minmax(6rem, 14rem) 4rem 1fr;
    gap: 1rem;
    padding: 0;
  }
  .row .size {
    margin: 0;
  }
  .row .tools {
    position: static;
    opacity: 1;
  }
</style>
