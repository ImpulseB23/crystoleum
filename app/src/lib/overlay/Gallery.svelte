<script lang="ts">
  import LessIcon from "@lucide/svelte/icons/chevron-left";
  import MoreIcon from "@lucide/svelte/icons/chevron-right";
  import FilterIcon from "@lucide/svelte/icons/list-filter";
  import GameIcon from "@lucide/svelte/icons/gamepad-2";
  import type { Clip } from "../api";
  import Thumbnail from "./Thumbnail.svelte";

  interface Props {
    clips: Clip[];
    onopen: (clip: Clip) => void;
  }
  let { clips, onopen }: Props = $props();

  const filters: { label: string; keep: (clip: Clip) => boolean }[] = [
    // Shared copies are duplicates of clips already listed.
    { label: "All", keep: (clip) => clip.kind !== "shared" },
    { label: "Favourites", keep: (clip) => clip.favourite },
    { label: "Replays", keep: (clip) => clip.kind === "replay" },
    { label: "Recordings", keep: (clip) => clip.kind === "recording" },
    { label: "Screenshots", keep: (clip) => clip.kind === "screenshot" },
    { label: "Shared", keep: (clip) => clip.kind === "shared" },
  ];
  let filter = $state(0);
  let picked = $state("");

  const games = $derived(["", ...new Set(clips.flatMap((clip) => clip.game ?? []))].sort((a, b) => a.localeCompare(b)));
  // A game stops being a choice once its last clip is gone.
  const game = $derived(games.includes(picked) ? picked : "");
  const shown = $derived(clips.filter((clip) => filters[filter].keep(clip) && (!game || clip.game === game)));

  const day = new Intl.DateTimeFormat(undefined, { weekday: "long", day: "numeric", month: "long" });
  const days = $derived.by(() => {
    const byDay = new Map<string, Clip[]>();
    for (const clip of shown) {
      const key = day.format(clip.modified);
      byDay.set(key, [...(byDay.get(key) ?? []), clip]);
    }
    return [...byDay];
  });

  const around = (length: number, at: number, by: number) => (at + by + length) % length;
  const stepGame = (by: number) => (picked = games[around(games.length, games.indexOf(game), by)]);
  const stepFilter = (by: number) => (filter = around(filters.length, filter, by));
</script>

<div class="row">
  <FilterIcon size="1.35rem" />
  <span class="text"><b>Show</b></span>
  <span class="stepper">
    <button aria-label="Previous" onclick={() => stepFilter(-1)}><LessIcon size="1.25rem" /></button>
    <output class="numeric">{filters[filter].label} ({shown.length})</output>
    <button aria-label="Next" onclick={() => stepFilter(1)}><MoreIcon size="1.25rem" /></button>
  </span>
</div>
{#if games.length > 2}
  <div class="row">
    <GameIcon size="1.35rem" />
    <span class="text"><b>Game</b></span>
    <span class="stepper">
      <button aria-label="Previous" onclick={() => stepGame(-1)}><LessIcon size="1.25rem" /></button>
      <output>{game || "All games"}</output>
      <button aria-label="Next" onclick={() => stepGame(1)}><MoreIcon size="1.25rem" /></button>
    </span>
  </div>
{/if}
<hr />

{#each days as [name, list] (name)}
  <h2>{name}</h2>
  <div class="grid">
    {#each list as clip (clip.path)}
      <Thumbnail {clip} {onopen} />
    {/each}
  </div>
{:else}
  <p>No clips</p>
{/each}

<style>
  h2 {
    flex: none;
    padding: 0.9rem 1.25rem 0.5rem;
    color: var(--dim);
    font-size: 0.9375rem;
    font-weight: 500;
  }
  .grid {
    grid-template-columns: repeat(3, 1fr);
  }
  .grid:last-child {
    padding-bottom: 1rem;
  }
  .row output {
    min-width: 11rem;
    max-width: 14rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  p {
    padding: 3rem 1.25rem;
    color: var(--dim);
    text-align: center;
  }
</style>
