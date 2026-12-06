<script lang="ts">
  import ClipCard from "./ClipCard.svelte";
  import ClipTable from "./ClipTable.svelte";
  import { fileSize, openFolder, type Clip } from "./api";
  import { isRecording, savedView, saveView, type ClipView } from "./clipStore.svelte";

  interface Props {
    clips: Clip[];
    folder: string;
    saveKey: string;
  }
  let { clips, folder, saveKey }: Props = $props();

  type Filter = "all" | "replays" | "recordings";
  let filter = $state<Filter>("all");

  let view = $state<ClipView>(savedView());
  const views: { value: ClipView; label: string }[] = [
    { value: "large", label: "Large" },
    { value: "small", label: "Small" },
    { value: "list", label: "List" },
    { value: "details", label: "Details" },
  ];

  function show(next: ClipView) {
    view = next;
    saveView(next);
  }
  const day = new Intl.DateTimeFormat(undefined, { weekday: "long", day: "numeric", month: "long" });

  const counts = $derived({
    all: clips.length,
    replays: clips.filter((c) => !isRecording(c)).length,
    recordings: clips.filter(isRecording).length,
  });
  const shown = $derived(
    filter === "all" ? clips : clips.filter((c) => isRecording(c) === (filter === "recordings")),
  );
  const groups = $derived.by(() => {
    const byDay = new Map<string, Clip[]>();
    for (const clip of shown) {
      const key = day.format(clip.modified);
      byDay.set(key, [...(byDay.get(key) ?? []), clip]);
    }
    return [...byDay];
  });
  const total = $derived(clips.reduce((sum, c) => sum + c.bytes, 0));

  const filters: { value: Filter; label: string }[] = [
    { value: "all", label: "All" },
    { value: "replays", label: "Replays" },
    { value: "recordings", label: "Recordings" },
  ];
</script>

{#if clips.length === 0}
  <div class="empty">
    <p class="lead">Nothing saved yet.</p>
    <p>
      {#if saveKey}Press <kbd>{saveKey}</kbd> in a game to keep what just happened.{:else}Use the
        button on the left to keep what just happened.{/if}
      Clips land in <span class="folder">{folder}</span>.
    </p>
  </div>
{:else}
  <header>
    <div class="filters" role="radiogroup" aria-label="Show">
      {#each filters as f}
        <button role="radio" aria-checked={filter === f.value} onclick={() => (filter = f.value)}>
          {f.label} <span class="count numeric">{counts[f.value]}</span>
        </button>
      {/each}
    </div>
    <div class="views" role="radiogroup" aria-label="View">
      {#each views as v}
        <button role="radio" aria-checked={view === v.value} onclick={() => show(v.value)}>{v.label}</button>
      {/each}
    </div>
  </header>

  {#if shown.length === 0}
    <p class="none">No {filter} yet.</p>
  {:else if view === "details"}
    <ClipTable clips={shown} />
  {:else}
    {#each groups as [label, items]}
      <h2>{label}</h2>
      <div class:large={view === "large"} class:small={view === "small"}>
        {#each items as clip (clip.path)}
          <ClipCard {clip} row={view === "list"} />
        {/each}
      </div>
    {/each}
  {/if}

  <button class="folder-link" onclick={openFolder} title={folder}>
    <span class="numeric">{fileSize(total)}</span> in {folder}, open folder
  </button>
{/if}

<style>
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    margin-bottom: 1.25rem;
  }

  .filters {
    display: flex;
    gap: 0.4rem;
  }
  .filters button {
    padding: 0.3rem 0.75rem;
    border: 1px solid var(--line);
    border-radius: 999px;
    background: transparent;
    color: var(--dim);
  }
  .filters button[aria-checked="true"] {
    border-color: var(--bone);
    color: var(--bone);
  }
  .count {
    margin-left: 0.2rem;
    font-size: var(--step--1);
    opacity: 0.7;
  }

  .views {
    display: flex;
    border: 1px solid var(--line);
    border-radius: 6px;
    overflow: hidden;
  }
  .views button {
    padding: 0.3rem 0.7rem;
    border: 0;
    background: transparent;
    color: var(--dim);
    font-size: var(--step--1);
  }
  .views button + button {
    border-left: 1px solid var(--line);
  }
  .views button[aria-checked="true"] {
    background: var(--raised);
    color: var(--bone);
  }

  .folder-link {
    display: block;
    margin-top: 1.75rem;
    padding: 0;
    text-align: left;
    overflow-wrap: anywhere;
    border: 0;
    background: transparent;
    color: var(--dim);
    font-size: var(--step--1);
  }
  .folder-link:hover {
    color: var(--bone);
  }

  h2 {
    margin: 1.5rem 0 0.6rem;
    font-size: var(--step--1);
    font-weight: 500;
    color: var(--dim);
  }
  header + h2 {
    margin-top: 0;
  }

  .large,
  .small {
    display: grid;
    gap: 1.1rem 0.9rem;
  }
  .large {
    grid-template-columns: repeat(auto-fill, minmax(300px, 1fr));
  }
  .small {
    grid-template-columns: repeat(auto-fill, minmax(170px, 1fr));
  }

  .none {
    color: var(--dim);
  }

  .empty {
    max-width: 30rem;
    padding-top: 3rem;
    color: var(--dim);
  }
  .lead {
    margin-bottom: 0.5rem;
    font-size: var(--step-2);
    font-weight: 600;
    color: var(--bone);
  }
  kbd {
    padding: 0.1rem 0.4rem;
    border: 1px solid var(--line);
    border-radius: 4px;
    font: inherit;
    color: var(--bone);
  }
  .folder {
    color: var(--bone);
    overflow-wrap: anywhere;
  }
</style>
