<script lang="ts">
  import StarIcon from "@lucide/svelte/icons/star";
  import { clipThumbnail, clock, type Clip } from "../api";
  import { durations, kindOf, loadDuration, whenVisible } from "../clipStore.svelte";

  interface Props {
    clip: Clip;
    onopen: (clip: Clip) => void;
  }
  let { clip, onopen }: Props = $props();

  let element: HTMLElement;
  let picture = $state("");
  const seconds = $derived(durations[clip.path]);
  const time = new Intl.DateTimeFormat(undefined, { timeStyle: "short" });

  $effect(() => {
    const wanted = clip;
    return whenVisible(element, () => {
      clipThumbnail(wanted).then((url) => (picture = url), () => {});
      loadDuration(wanted);
    });
  });
</script>

<button bind:this={element} onclick={() => onopen(clip)} aria-label="{kindOf(clip)}, {time.format(clip.modified)}">
  {#if picture}<img src={picture} alt="" draggable="false" />{/if}
  {#if seconds !== undefined}<span class="length numeric">{clock(seconds)}</span>{/if}
  {#if clip.favourite}<span class="star"><StarIcon size="0.9rem" fill="currentColor" /></span>{/if}
</button>

<style>
  span {
    position: absolute;
    border-radius: 4px;
    background: rgb(13 10 16 / 0.75);
    color: var(--bone);
  }
  .length {
    right: 0.35rem;
    bottom: 0.35rem;
    padding: 0.05rem 0.35rem;
    font-size: 0.8125rem;
  }
  .star {
    display: grid;
    top: 0.35rem;
    right: 0.35rem;
    padding: 0.2rem;
    color: var(--amber);
  }
</style>
