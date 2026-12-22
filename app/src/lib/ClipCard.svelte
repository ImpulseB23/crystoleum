<script lang="ts">
  import { hint } from "./hints.svelte";
  import SelectedIcon from "@lucide/svelte/icons/check";
  import StarIcon from "@lucide/svelte/icons/star";
  import ClipActions from "./ClipActions.svelte";
  import { clipMenu } from "./clipMenu";
  import { openMenu } from "./menu.svelte";
  import GameIcon from "./GameIcon.svelte";
  import MutedIcon from "@lucide/svelte/icons/volume-x";
  import VideoIcon from "@lucide/svelte/icons/film";
  import ScreenshotIcon from "@lucide/svelte/icons/image";
  import { clipThumbnail, clipUrl, clock, deleteClip, dragClips, fileSize, setFavourite, timeLeft, type Clip } from "./api";
  import { smooth } from "./smooth";
  import {
    durations,
    kindOf,
    library,
    loadDuration,
    picking,
    player,
    selected,
    dragged,
    togglePicked,
    whenVisible,
  } from "./clipStore.svelte";

  interface Props {
    clip: Clip;
    /** A row with a small picture instead of a card. */
    row?: boolean;
  }
  let { clip, row = false }: Props = $props();

  let element: HTMLElement;
  let thumbnail = $state<string | null>(null);
  /** The clip plays silently over its thumbnail while the pointer rests on it. */
  let previewing = $state(false);
  let hover: ReturnType<typeof setTimeout> | undefined;
  let preview = $state<HTMLVideoElement>();
  let picture = $state<HTMLCanvasElement>();
  $effect(() => {
    if (preview && picture) return smooth(picture, preview, "cover");
  });

  const picked = $derived(selected.has(clip.path));

  async function remove(event: KeyboardEvent) {
    if (event.key !== "Delete" || selected.size) return;
    try {
      await deleteClip(clip.path);
      library.version++;
    } catch (error) {
      library.failure = String(error);
    }
  }

  async function star() {
    await setFavourite(clip.path, !clip.favourite);
    library.version++;
  }

  function enter() {
    if (clip.kind === "screenshot") return;
    hover = setTimeout(() => (previewing = true), 350);
  }

  function leave() {
    clearTimeout(hover);
    previewing = false;
  }

  // A replay's moment is at its end, so the preview starts a few seconds before it.
  function start(event: Event) {
    const video = event.currentTarget as HTMLVideoElement;
    if (clip.kind === "replay") video.currentTime = Math.max(0, video.duration - 8);
  }

  const time = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });
  const kind = $derived(kindOf(clip));
  const TypeIcon = $derived(clip.kind === "screenshot" ? ScreenshotIcon : VideoIcon);
  const seconds = $derived(durations[clip.path]);

  $effect(() => {
    const current = clip;
    return whenVisible(element, () => {
      clipThumbnail(current).then((url) => (thumbnail = url), () => {});
      loadDuration(current);
    });
  });
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<article
  bind:this={element}
  class:row
  class:picked
  class:selecting={picking.on}
  onclick={(event) => {
    if (picking.on && !(event.target as HTMLElement).closest(".tools, .marks button")) togglePicked(clip.path);
  }}
  oncontextmenu={(event) => openMenu(event, clipMenu(clip))}
  onkeydown={remove}
>
  <button
    class="frame"
    draggable="true"
    ondragstart={(event) => {
      // The browser's own drag only works inside the window; Windows takes over to carry the file.
      event.preventDefault();
      leave();
      dragClips(dragged(clip.path)).catch(() => {});
    }}
    onpointerenter={enter}
    onpointerleave={leave}
    onclick={(event) => {
      // While selecting, the click belongs to the whole card.
      if (picking.on) return;
      if (event.ctrlKey) {
        event.stopPropagation();
        picking.on = true;
        togglePicked(clip.path);
      } else player.clip = clip;
    }}
    aria-label="Play {kind.toLowerCase()} from {time.format(clip.modified)}"
  >
    {#if thumbnail}
      <img src={thumbnail} alt="" draggable="false" />
    {/if}
    {#if previewing}
      <video bind:this={preview} src={clipUrl(clip)} muted autoplay loop playsinline onloadedmetadata={start}></video>
      <canvas bind:this={picture} hidden></canvas>
    {/if}
    <span class="length numeric">
      <TypeIcon size={row ? 11 : 12} />{#if seconds !== undefined && !row}{clock(seconds)}{/if}
    </span>
    {#if clip.keptUntil && !row}
      <span class="kept" {@attach hint(`Audio muted, recoverable for ${timeLeft(clip.keptUntil)}`)}><MutedIcon size={13} /></span>
    {/if}
  </button>
  <div class="meta">
    <span class="when numeric">{time.format(clip.modified)}</span>
    <span class="kind" {@attach hint(clip.game)}>
      {#if clip.game}<GameIcon name={clip.game} size={14} />{/if}
      <span>{clip.game ?? kind}</span>
    </span>
    {#if row}
      <span class="duration numeric">{seconds === undefined ? "" : clock(seconds)}</span>
    {/if}
    <span class="size numeric">{fileSize(clip.bytes)}</span>
  </div>
  <div class="tools"><ClipActions {clip} overlay={!row} /></div>
  <div class="marks">
    <button class="mark" class:on={clip.favourite} aria-pressed={clip.favourite} aria-label="Favourite" {@attach hint("Favourite")} onclick={star}>
      <StarIcon size={15} fill={clip.favourite ? "currentColor" : "none"} />
    </button>
    {#if picking.on}
      <span class="mark tick" class:on={picked} aria-hidden="true"><SelectedIcon size={15} /></span>
    {/if}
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
  img,
  video {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  video,
  canvas {
    position: absolute;
    inset: 0;
  }
  canvas {
    width: 100%;
    height: 100%;
  }
  .length {
    position: absolute;
    right: 6px;
    bottom: 6px;
    display: flex;
    align-items: center;
    gap: 0.3rem;
    min-height: 1.3rem;
    padding: 0.05rem 0.4rem;
    border-radius: 4px;
    background: rgb(23 19 28 / 0.85);
    font-size: var(--step--1);
  }
  .length :global(svg) {
    color: var(--dim);
  }
  .row .length {
    right: 2px;
    bottom: 2px;
    min-height: 0;
    padding: 0.12rem;
    border-radius: 3px;
  }
  .kept {
    position: absolute;
    left: 6px;
    bottom: 6px;
    display: flex;
    padding: 0.25rem;
    border-radius: 4px;
    background: rgb(23 19 28 / 0.85);
    color: var(--dim);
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
    display: flex;
    align-items: center;
    gap: 0.35rem;
    min-width: 0;
  }
  .kind span {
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
  .tools:focus-within {
    opacity: 1;
  }

  .marks {
    position: absolute;
    top: 6px;
    right: 6px;
    display: flex;
    gap: 4px;
  }
  .mark {
    display: grid;
    place-items: center;
    width: 1.6rem;
    height: 1.6rem;
    border: 0;
    border-radius: 5px;
    background: rgb(23 19 28 / 0.85);
    color: var(--bone);
    opacity: 0;
  }
  .mark.on {
    color: var(--amber);
    opacity: 1;
  }
  article:hover .mark,
  .selecting .mark,
  .mark:focus-visible {
    opacity: 1;
  }
  .tick {
    border: 1px solid var(--dim);
    color: transparent;
  }
  .tick.on {
    border-color: var(--amber);
    background: var(--amber);
    color: var(--ink);
  }
  .row .tick.on {
    background: var(--amber);
  }
  .selecting {
    cursor: pointer;
  }
  .picked .frame {
    border-color: var(--amber);
    outline: 1px solid var(--amber);
  }
  .row .marks {
    position: static;
    order: 3;
  }
  .row .mark {
    background: transparent;
    opacity: 1;
  }

  /* List layout: one line per clip. */
  .row {
    container-type: inline-size;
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
    grid-template-columns: 4rem minmax(0, 14rem) 4rem 1fr;
    gap: 1rem;
    min-width: 0;
    padding: 0;
  }
  .row .meta > * {
    white-space: nowrap;
  }
  /* A narrow row drops the length: the time, what it is and its size stay. */
  @container (max-width: 30rem) {
    .row .meta {
      grid-template-columns: 3.5rem minmax(0, 1fr) auto;
      gap: 0.75rem;
    }
    .row .duration {
      display: none;
    }
  }
  .row .size {
    margin: 0;
  }
  .row .tools {
    position: static;
    opacity: 1;
  }
</style>
