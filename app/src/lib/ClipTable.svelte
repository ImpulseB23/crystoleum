<script lang="ts">
  import ClipActions from "./ClipActions.svelte";
  import { clock, dragClip, fileSize, type Clip } from "./api";
  import { durations, kindOf, loadDuration, picking, player, selected, togglePicked, whenVisible } from "./clipStore.svelte";

  let { clips }: { clips: Clip[] } = $props();

  type Column = "name" | "game" | "date" | "kind" | "length" | "size";
  /** The clip whose menu a right-click opened. */
  let menu = $state<string | null>(null);
  let sort = $state<{ column: Column; descending: boolean }>({ column: "date", descending: true });

  const hasGames = $derived(clips.some((c) => c.game));
  const columns = $derived<{ id: Column; label: string; numeric?: boolean }[]>([
    { id: "name", label: "Name" },
    ...(hasGames ? [{ id: "game" as const, label: "Game" }] : []),
    { id: "date", label: "Date" },
    { id: "kind", label: "Type" },
    { id: "length", label: "Length", numeric: true },
    { id: "size", label: "Size", numeric: true },
  ]);

  const date = new Intl.DateTimeFormat(undefined, {
    day: "numeric",
    month: "short",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });

  function value(clip: Clip, column: Column): string | number {
    switch (column) {
      case "name":
        return clip.name.toLowerCase();
      case "game":
        return clip.game?.toLowerCase() ?? "";
      case "date":
        return clip.modified;
      case "kind":
        return kindOf(clip);
      case "length":
        // Lengths that haven't loaded yet sort as shortest.
        return durations[clip.path] ?? -1;
      case "size":
        return clip.bytes;
    }
  }

  const sorted = $derived(
    [...clips].sort((a, b) => {
      const [x, y] = [value(a, sort.column), value(b, sort.column)];
      const order = x < y ? -1 : x > y ? 1 : b.modified - a.modified;
      return sort.descending ? -order : order;
    }),
  );

  function sortBy(column: Column) {
    sort =
      sort.column === column
        ? { column, descending: !sort.descending }
        : // Newest, longest and biggest first; names, games and types A to Z.
          { column, descending: !["name", "game", "kind"].includes(column) };
  }

  function lazyLength(node: HTMLElement, clip: Clip) {
    const stop = whenVisible(node, () => loadDuration(clip));
    return { destroy: stop };
  }
</script>

<div class="sideways">
<table>
  <thead>
    <tr>
      {#each columns as column}
        <th
          class:numeric={column.numeric}
          aria-sort={sort.column === column.id ? (sort.descending ? "descending" : "ascending") : "none"}
        >
          <button onclick={() => sortBy(column.id)}>
            {column.label}
            {#if sort.column === column.id}
              <span class="arrow" aria-hidden="true">{sort.descending ? "▾" : "▴"}</span>
            {/if}
          </button>
        </th>
      {/each}
      <th><span class="hidden">Actions</span></th>
    </tr>
  </thead>
  <tbody>
    {#each sorted as clip (clip.path)}
      <tr
        class:picked={selected.has(clip.path)}
        use:lazyLength={clip}
        oncontextmenu={(event) => {
          event.preventDefault();
          menu = clip.path;
        }}
      >
        <td class="name">
          <button
            draggable="true"
            ondragstart={(event) => {
              event.preventDefault();
              dragClip(clip.path).catch(() => {});
            }}
            onclick={(event) => {
              if (picking.on || event.ctrlKey) {
                picking.on = true;
                togglePicked(clip.path);
              } else player.clip = clip;
            }}
            title="Play {clip.name}"
          >
            {clip.name}
          </button>
        </td>
        {#if hasGames}<td>{clip.game ?? ""}</td>{/if}
        <td class="numeric">{date.format(clip.modified)}</td>
        <td>{kindOf(clip)}</td>
        <td class="numeric right">{durations[clip.path] === undefined ? "" : clock(durations[clip.path])}</td>
        <td class="numeric right">{fileSize(clip.bytes)}</td>
        <td class="tools">
          <ClipActions {clip} bind:open={() => menu === clip.path, (open) => (menu = open ? clip.path : null)} />
        </td>
      </tr>
    {/each}
  </tbody>
</table>
</div>

<style>
  .picked {
    background: color-mix(in srgb, var(--amber) 12%, transparent);
  }
  /* Too many columns for a narrow window: the table scrolls sideways, the page doesn't. */
  .sideways {
    overflow-x: auto;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: var(--step--1);
  }

  th {
    position: sticky;
    top: -1.5rem;
    padding: 0;
    background: var(--ink);
    border-bottom: 1px solid var(--line);
    text-align: left;
    font-weight: 500;
    z-index: 1;
  }
  th button {
    width: 100%;
    padding: 0.5rem 0.75rem 0.5rem 0;
    border: 0;
    background: transparent;
    color: var(--dim);
    text-align: inherit;
  }
  th button:hover,
  th[aria-sort]:not([aria-sort="none"]) button {
    color: var(--bone);
  }
  th.numeric {
    text-align: right;
  }
  .arrow {
    color: var(--amber);
  }

  td {
    padding: 0.45rem 0.75rem 0.45rem 0;
    border-bottom: 1px solid var(--line);
    color: var(--dim);
    white-space: nowrap;
  }
  tbody tr:hover td {
    background: var(--surface);
  }
  .right {
    text-align: right;
  }

  /* Takes whatever width the other columns leave, and truncates within it. */
  .name {
    max-width: 0;
    width: 100%;
  }
  .name button {
    display: block;
    width: 100%;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--bone);
    text-align: left;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name button:hover {
    color: var(--amber);
  }

  .tools {
    padding: 0;
    white-space: nowrap;
  }

  .hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
</style>
