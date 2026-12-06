<script lang="ts">
  import { clipSeconds, clipThumbnail, clock, fileSize, openClip, revealClip, type Clip } from "./api";

  let { clip }: { clip: Clip } = $props();

  let card: HTMLElement;
  let thumbnail = $state<string | null>(null);
  let seconds = $state<number | null>(null);

  const time = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });
  const kind = $derived(clip.name.includes("Recording") ? "Recording" : "Replay");

  // Thumbnails are only fetched for cards that scroll into view.
  $effect(() => {
    const current = clip;
    const observer = new IntersectionObserver(
      (entries) => {
        if (!entries.some((e) => e.isIntersecting)) return;
        observer.disconnect();
        clipThumbnail(current).then((url) => (thumbnail = url), () => {});
        clipSeconds(current.path).then((s) => (seconds = s), () => {});
      },
      { rootMargin: "200px" },
    );
    observer.observe(card);
    return () => observer.disconnect();
  });
</script>

<article bind:this={card}>
  <button class="frame" onclick={() => openClip(clip.path)} aria-label="Play {kind.toLowerCase()} from {time.format(clip.modified)}">
    {#if thumbnail}
      <img src={thumbnail} alt="" draggable="false" />
    {/if}
    {#if seconds !== null}
      <span class="length numeric">{clock(seconds)}</span>
    {/if}
  </button>
  <div class="meta">
    <span class="when numeric">{time.format(clip.modified)}</span>
    <span class="kind" class:recording={kind === "Recording"}>{kind}</span>
    <span class="size numeric">{fileSize(clip.bytes)}</span>
  </div>
  <button class="reveal" onclick={() => revealClip(clip.path)}>Show in folder</button>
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
  .size {
    color: var(--dim);
    font-size: var(--step--1);
  }
  .kind.recording {
    color: var(--coral);
  }
  .size {
    margin-left: auto;
  }

  .reveal {
    position: absolute;
    top: 6px;
    left: 6px;
    padding: 0.2rem 0.5rem;
    border: 0;
    border-radius: 4px;
    background: rgb(23 19 28 / 0.85);
    font-size: var(--step--1);
    opacity: 0;
  }
  article:hover .reveal,
  .reveal:focus-visible {
    opacity: 1;
  }
</style>
