<script lang="ts">
  import { hint } from "./hints.svelte";
  import JoinIcon from "@lucide/svelte/icons/combine";
  import AllIcon from "@lucide/svelte/icons/list-checks";
  import MoreIcon from "@lucide/svelte/icons/ellipsis";
  import CopyIcon from "@lucide/svelte/icons/copy";
  import SearchIcon from "@lucide/svelte/icons/search";
  import CompressIcon from "@lucide/svelte/icons/shrink";
  import DeleteIcon from "@lucide/svelte/icons/trash";
  import SelectIcon from "@lucide/svelte/icons/square-check-big";
  import FolderIcon from "@lucide/svelte/icons/folder";
  import LargeIcon from "@lucide/svelte/icons/grid-2x2";
  import SmallIcon from "@lucide/svelte/icons/grid-3x3";
  import ListIcon from "@lucide/svelte/icons/list";
  import VideoIcon from "@lucide/svelte/icons/film";
  import ScreenshotIcon from "@lucide/svelte/icons/image";
  import FilterIcon from "@lucide/svelte/icons/list-filter";
  import DetailsIcon from "@lucide/svelte/icons/table-2";
  import ClipCard from "./ClipCard.svelte";
  import ClipTable from "./ClipTable.svelte";
  import Player from "./Player.svelte";
  import CompressDialog from "./CompressDialog.svelte";
  import ExportDialog from "./ExportDialog.svelte";
  import { menu, openMenuAt, type MenuEntry } from "./menu.svelte";
  import ExportIcon from "@lucide/svelte/icons/folder-output";
  import RenameDialog from "./RenameDialog.svelte";
  import ShareDialog from "./ShareDialog.svelte";
  import { copyClips, deleteClip, fileSize, joinClips, openFolder, type Clip } from "./api";
  import { compress, exporting, library, picking, player, savedView, saveView, selected, type ClipView } from "./clipStore.svelte";

  interface Props {
    clips: Clip[];
    folder: string;
    shortcuts: { keys: string; label: string }[];
  }
  let { clips, folder, shortcuts }: Props = $props();

  // The player follows its clip: renamed or deleted elsewhere, it goes back to the list.
  $effect(() => {
    const open = player.clip;
    if (open && !clips.some((c) => c.path === open.path)) player.clip = null;
  });

  type Filter = "all" | "favourites" | "replays" | "recordings" | "shared";
  type Media = "all" | "videos" | "screenshots";

  let query = $state("");

  // Ticked clips that have since gone are forgotten.
  $effect(() => {
    for (const path of selected) if (!clips.some((c) => c.path === path)) selected.delete(path);
  });

  // Screenshots can be ticked too, but there is nothing in them to compress.
  const videos = $derived(clips.filter((clip) => selected.has(clip.path) && clip.kind !== "screenshot"));

  let joining = $state(false);

  let barWidth = $state(0);
  let headWidth = $state(0);
  // Below this the type switch shows icons in place of words.
  const brief = $derived(headWidth < 900);
  // Narrower still, the two lists share one button.
  const folded = $derived(headWidth < 560);
  /** How much of the toolbar fits: every button with its name, icons alone, or only the menu. */
  const room = $derived(barWidth >= 580 ? "wide" : barWidth >= 430 ? "icons" : "tight");

  function toggleAll() {
    if (all) selected.clear();
    else for (const clip of shown) selected.add(clip.path);
  }

  /** What's done less often with the ticked clips, and whatever the toolbar has no room for. */
  function more(event: MouseEvent) {
    const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
    const items: MenuEntry[] = [];
    if (room === "tight") {
      items.push({ label: "Copy", icon: CopyIcon, action: copySelected });
      if (videos.length) items.push({ label: "Export", icon: ExportIcon, action: () => (exporting.clips = videos) });
    }
    if (videos.length) items.push({ label: "Compress", icon: CompressIcon, action: () => (compress.clips = videos) });
    if (videos.length > 1) items.push({ label: "Join", icon: JoinIcon, disabled: joining, action: joinSelected });
    if (room === "tight") items.push("separator", { label: "Delete", icon: DeleteIcon, action: deleteSelected });
    openMenuAt(box.left, box.bottom + 4, items);
  }

  function filterMenu(event: MouseEvent) {
    const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
    const items: MenuEntry[] = filters.map((f) => ({
      label: `${f.label} (${sets[f.value].length})`,
      checked: filter === f.value,
      action: () => (chosen = f.value),
    }));
    if (games.length) {
      items.push("separator", { label: "All games", checked: !game, action: () => (picked = "") });
      for (const name of games) items.push({ label: name, checked: game === name, action: () => (picked = name) });
    }
    openMenuAt(box.left, box.bottom + 4, items);
  }

  /** Joins the ticked clips into one, oldest first. */
  async function joinSelected() {
    const ordered = [...videos].sort((a, b) => a.modified - b.modified);
    joining = true;
    library.notice = `Joining ${ordered.length} clips`;
    try {
      await joinClips(ordered.map((clip) => clip.path));
      stopPicking();
      library.notice = "Joined into a new clip";
    } catch (error) {
      library.failure = String(error);
    } finally {
      joining = false;
      library.version++;
    }
  }

  async function copySelected() {
    try {
      await copyClips([...selected]);
      library.notice = `Copied ${selected.size} to clipboard`;
      stopPicking();
    } catch (error) {
      library.failure = String(error);
    }
  }

  function stopPicking() {
    selected.clear();
    picking.on = false;
  }

  /** Deletes the ticked clips. Any that couldn't be deleted stay ticked, to try again. */
  async function deleteSelected() {
    for (const path of [...selected]) {
      try {
        await deleteClip(path);
        selected.delete(path);
      } catch (error) {
        library.failure = String(error);
      }
    }
    if (!selected.size) stopPicking();
    library.version++;
  }
  let chosen = $state<Filter>("all");
  let media = $state<Media>("all");
  const medias = [
    { value: "all", label: "All", icon: undefined },
    { value: "videos", label: "Videos", icon: VideoIcon },
    { value: "screenshots", label: "Screenshots", icon: ScreenshotIcon },
  ] as const;

  let view = $state<ClipView>(savedView());
  const views = [
    { value: "large", label: "Large", icon: LargeIcon },
    { value: "small", label: "Small", icon: SmallIcon },
    { value: "list", label: "List", icon: ListIcon },
    { value: "details", label: "Details", icon: DetailsIcon },
  ] as const;

  function show(next: ClipView) {
    view = next;
    saveView(next);
  }
  const day = new Intl.DateTimeFormat(undefined, { weekday: "long", day: "numeric", month: "long" });

  let picked = $state("");
  const games = $derived(
    [...new Set(clips.flatMap((c) => (c.game ? [c.game] : [])))].sort((a, b) => a.localeCompare(b)),
  );
  // A game stops being a choice once its last clip is deleted.
  const game = $derived(games.includes(picked) ? picked : "");
  const words = $derived(query.trim().toLowerCase());
  const ofGame = $derived(
    clips.filter(
      (c) =>
        (!game || c.game === game) &&
        (!words || c.name.toLowerCase().includes(words)) &&
        (media === "all" || (c.kind === "screenshot") === (media === "screenshots")),
    ),
  );

  const everyFilter: { value: Filter; label: string; video?: true }[] = [
    { value: "all", label: "All" },
    { value: "favourites", label: "Favourites" },
    { value: "replays", label: "Replays", video: true },
    { value: "recordings", label: "Recordings", video: true },
    { value: "shared", label: "Shared" },
  ];
  // A screenshot is never a replay or a recording, so those aren't offered among screenshots.
  const filters = $derived(everyFilter.filter((f) => media !== "screenshots" || !f.video));
  const filter = $derived(filters.some((f) => f.value === chosen) ? chosen : "all");

  // Shared copies are duplicates of clips already listed, so All leaves them out.
  const sets = $derived({
    all: ofGame.filter((c) => c.kind !== "shared"),
    favourites: ofGame.filter((c) => c.favourite),
    replays: ofGame.filter((c) => c.kind === "replay"),
    recordings: ofGame.filter((c) => c.kind === "recording"),
    shared: ofGame.filter((c) => c.kind === "shared"),
  });
  const shown = $derived(sets[filter]);
  const all = $derived(shown.length > 0 && shown.every((clip) => selected.has(clip.path)));
  const allLabel = $derived(all ? "Select none" : "Select all");
  const groups = $derived.by(() => {
    const byDay = new Map<string, Clip[]>();
    for (const clip of shown) {
      const key = day.format(clip.modified);
      byDay.set(key, [...(byDay.get(key) ?? []), clip]);
    }
    return [...byDay];
  });
  const total = $derived(clips.reduce((sum, c) => sum + c.bytes, 0));

</script>

<svelte:window
  onkeydown={(event) => {
    // A key pressed in a menu or a dialog is that one's to handle.
    if (menu.at || (event.target as Element).closest("dialog")) return;
    const typing = event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement;
    if (event.key === "Delete" && selected.size && !player.clip && !typing) deleteSelected();
    if (event.key === "Escape" && picking.on && !player.clip) stopPicking();
  }}
/>

<ShareDialog />
<CompressDialog />
<ExportDialog />
<RenameDialog />

{#if player.clip}
  {@const at = shown.findIndex((c) => c.path === player.clip?.path)}
  <Player clip={player.clip} previous={shown[at - 1]} next={at < 0 ? undefined : shown[at + 1]} />
{:else if clips.length === 0}
  <div class="empty">
    <p class="lead">No clips yet</p>
    <dl>
      {#each shortcuts as shortcut}
        <dt>{shortcut.label}</dt>
        <dd><kbd>{shortcut.keys}</kbd></dd>
      {/each}
    </dl>
    <button class="folder" onclick={() => openFolder()}><FolderIcon size={16} />Open folder</button>
  </div>
{:else}
  <header data-one-line bind:clientWidth={headWidth}>
    {#if picking.on}
      <div class="chosen" class:brief={room !== "wide"} role="toolbar" aria-label="Selected clips" bind:clientWidth={barWidth}>
        <span class="numeric">{selected.size}{room === "wide" ? " selected" : ""}</span>
        <button aria-label={allLabel} {@attach hint(room === "wide" ? undefined : allLabel)} onclick={toggleAll}>
          {#if room === "wide"}{allLabel}{:else}<AllIcon size={15} />{/if}
        </button>
        {#if room !== "tight"}
          <button {@attach hint("Copy")} disabled={!selected.size} onclick={copySelected}><CopyIcon size={15} /><span>Copy</span></button>
          {#if videos.length}
            <button {@attach hint("Export")} onclick={() => (exporting.clips = videos)}>
              <ExportIcon size={15} /><span>Export</span>
            </button>
          {/if}
          <button {@attach hint("Delete")} disabled={!selected.size} onclick={deleteSelected}>
            <DeleteIcon size={15} /><span>Delete</span>
          </button>
        {/if}
        {#if videos.length || room === "tight"}
          <button aria-label="More" {@attach hint("More")} aria-haspopup="menu" disabled={!selected.size} onclick={more}><MoreIcon size={15} /></button>
        {/if}
        <button class="done" onclick={stopPicking}>Done</button>
      </div>
    {:else}
      <div class="media" class:brief role="radiogroup" aria-label="Type">
        {#each medias as m}
          <button class:pictured={m.icon} role="radio" aria-checked={media === m.value} aria-label={m.label} {@attach hint(m.icon && brief ? m.label : undefined)} onclick={() => (media = m.value)}>
            {#if m.icon}<m.icon size={15} />{/if}<span>{m.label}</span>
          </button>
        {/each}
      </div>
      {#if folded}
        <button class="filter" class:narrowed={filter !== "all" || game} aria-label="Filter" aria-haspopup="menu" {@attach hint("Filter")} onclick={filterMenu}>
          <FilterIcon size={15} />
        </button>
      {:else}
        <select aria-label="Show" value={filter} onchange={(e) => (chosen = e.currentTarget.value as Filter)}>
          <button><selectedcontent></selectedcontent></button>
          {#each filters as f}
            <option value={f.value}>{f.label} ({sets[f.value].length})</option>
          {/each}
        </select>
        {#if games.length}
          <select aria-label="Game" value={game} onchange={(e) => (picked = e.currentTarget.value)}>
            <button><selectedcontent></selectedcontent></button>
            <option value="">All games</option>
            {#each games as name}
              <option value={name}>{name}</option>
            {/each}
          </select>
        {/if}
      {/if}
      <label class="search">
        <SearchIcon size={15} />
        <input type="search" placeholder="Search" aria-label="Search clips" bind:value={query} />
      </label>
    {/if}
    {#if !picking.on}
      <button class="select" onclick={() => (picking.on = true)}><SelectIcon size={15} /><span>Select</span></button>
    {/if}
    <div class="views" class:away={picking.on} role="radiogroup" aria-label="View">
      {#each views as v}
        <button role="radio" aria-checked={view === v.value} aria-label={v.label} {@attach hint(v.label)} onclick={() => show(v.value)}>
          <v.icon size={16} />
        </button>
      {/each}
    </div>
  </header>

  {#if shown.length === 0}
    <p class="none">Nothing here yet</p>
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

  <button class="folder-link" onclick={openFolder} {@attach hint(folder)}>
    <FolderIcon size={15} />
    {folder} <span class="numeric">({fileSize(total)})</span>
  </button>
{/if}

<style>
  /* One bar, one height: what to show on the left, how to show it on the right. */
  /* Always one line. When the window is narrow the search box gives up its width first, then
     the buttons drop their words and keep their icons. */
  header {
    container-type: inline-size;
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin-bottom: 1.25rem;
  }
  header > :global(*) {
    min-height: 2.25rem;
  }
  .search {
    /* Gives up its width long before anything else in the line does. */
    flex: 1 100 8rem;
    max-width: 15rem;
    min-width: 2.25rem;
    overflow: hidden;
    display: flex;
    align-items: center;
    gap: 0.4rem;
    padding: 0 0.6rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--ink);
    color: var(--dim);
  }
  .search:focus-within {
    border-color: var(--dim);
  }
  .search input {
    flex: 1;
    min-width: 0;
    padding: 0;
    border: 0;
    outline: 0;
    background: transparent;
    color: var(--bone);
    font-size: var(--step--1);
    user-select: text;
    -webkit-user-select: text;
  }
  .chosen {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 0.5rem;
    min-width: 0;
    font-size: var(--step--1);
    color: var(--dim);
  }
  .chosen button {
    align-self: stretch;
    padding: 0 0.8rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: transparent;
    color: var(--bone);
  }
  .chosen > * {
    flex: none;
    min-height: 2.25rem;
    white-space: nowrap;
  }
  .chosen > span {
    display: inline-flex;
    align-items: center;
  }
  .chosen button {
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
  }
  .chosen.brief button span {
    display: none;
  }
  @container (max-width: 36rem) {
    .select span {
      display: none;
    }
    .select {
      padding: 0 0.6rem;
    }
    .views button,
    .media button {
      padding: 0 0.5rem;
    }
  }
  /* The narrowest the window goes: everything sits a little closer together. */
  @container (max-width: 29rem) {
    header select {
      gap: 0.3rem;
      padding-inline: 0.55rem;
    }
    .views button,
    .media button {
      padding: 0 0.42rem;
    }
    .search {
      margin-inline: -0.1rem;
    }
  }
  .search :global(svg) {
    flex: none;
  }
  .chosen button:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .chosen .done {
    margin-left: auto;
    border-color: var(--amber);
    color: var(--amber);
  }
  .select {
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
    flex: none;
    margin-left: auto;
    padding: 0 0.8rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: transparent;
    font-size: var(--step--1);
  }
  .select:hover {
    border-color: var(--dim);
  }
  .select + .views {
    margin-left: 0;
  }
  /* The selection bar has the line to itself. */
  .views.away {
    display: none;
  }
  .chosen button:hover {
    border-color: var(--dim);
  }

  /* As wide as what they say, up to a limit: a long game name is cut short with an ellipsis. */
  header select {
    flex: none;
    max-width: 14rem;
    font-size: var(--step--1);
    white-space: nowrap;
  }

  .views,
  .media {
    flex: none;
    display: flex;
    border: 1px solid var(--line);
    border-radius: 8px;
    overflow: hidden;
  }
  .views {
    margin-left: auto;
  }
  .views button,
  .media button {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    padding: 0 0.65rem;
    border: 0;
    background: transparent;
    color: var(--dim);
    font-size: var(--step--1);
    white-space: nowrap;
  }
  .views button + button,
  .media button + button {
    border-left: 1px solid var(--line);
  }
  .views button[aria-checked="true"],
  .media button[aria-checked="true"] {
    background: var(--raised);
    color: var(--bone);
  }
  .media.brief .pictured span {
    display: none;
  }
  .media.brief button {
    padding: 0 0.5rem;
  }
  .filter {
    flex: none;
    display: flex;
    align-items: center;
    padding: 0 0.6rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: transparent;
    color: var(--dim);
  }
  .filter:hover {
    border-color: var(--dim);
  }
  .filter.narrowed {
    border-color: var(--amber);
    color: var(--amber);
  }

  .folder-link {
    display: flex;
    align-items: center;
    gap: 0.4rem;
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
  /* A wider window fits more cards, and what's left over is shared out among them, so a row
     always reaches the right edge. */
  .large {
    grid-template-columns: repeat(auto-fill, minmax(300px, 1fr));
  }
  .small {
    grid-template-columns: repeat(auto-fill, minmax(190px, 1fr));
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
  .empty dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 0.6rem 1.5rem;
    align-items: center;
    margin: 1.25rem 0 1.5rem;
  }
  .folder {
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.45rem 0.9rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: transparent;
    color: var(--bone);
  }
  .folder:hover {
    border-color: var(--dim);
  }
  kbd {
    padding: 0.1rem 0.4rem;
    border: 1px solid var(--line);
    border-radius: 4px;
    font: inherit;
    color: var(--bone);
  }
</style>
