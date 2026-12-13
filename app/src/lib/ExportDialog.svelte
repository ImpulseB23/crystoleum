<script lang="ts">
  import BrowseIcon from "@lucide/svelte/icons/folder-open";
  import { open } from "@tauri-apps/plugin-dialog";
  import { exportClips, revealClip } from "./api";
  import { exporting, picking, selected } from "./clipStore.svelte";
  import { hint } from "./hints.svelte";

  const FOLDER_KEY = "crystoleum.exportFolder";
  const SEPARATE_KEY = "crystoleum.exportSeparate";
  const MIX = "Mix";

  let dialog: HTMLDialogElement;
  let folder = $state(localStorage.getItem(FOLDER_KEY));
  let separate = $state(localStorage.getItem(SEPARATE_KEY) === "true");
  /** Tracks left out, by name. Everything but the mix goes along unless it's turned off. */
  let dropped = $state<string[]>([]);
  let mix = $state(false);
  let busy = $state(false);
  let error = $state<string | null>(null);

  const clips = $derived(exporting.clips);
  /** Every track name among the clips. One recorded without separate tracks has a single "Audio". */
  const names = $derived([...new Set(clips.flatMap((clip) => (clip.tracks.length ? clip.tracks : ["Audio"])))]);
  const mixed = $derived(clips.some((clip) => clip.mixed && clip.tracks.length));
  const kept = $derived(names.filter((name) => !dropped.includes(name)));
  const count = $derived(kept.length + (mixed && mix ? 1 : 0));

  $effect(() => {
    if (clips.length) {
      error = null;
      dropped = [];
      mix = false;
      dialog.showModal();
      dialog.focus();
    } else if (dialog.open) {
      dialog.close();
    }
  });

  function toggle(name: string) {
    dropped = dropped.includes(name) ? dropped.filter((other) => other !== name) : [...dropped, name];
  }

  function setSeparate(on: boolean) {
    separate = on;
    localStorage.setItem(SEPARATE_KEY, String(on));
  }

  async function browse() {
    const picked = await open({ directory: true, defaultPath: folder ?? undefined });
    if (typeof picked !== "string") return;
    folder = picked;
    localStorage.setItem(FOLDER_KEY, picked);
  }

  async function run() {
    busy = true;
    error = null;
    try {
      const first = await exportClips(
        clips.map((clip) => clip.path),
        { tracks: kept, mix: mixed && mix, separate: separate && count > 1, folder },
      );
      selected.clear();
      picking.on = false;
      dialog.close();
      await revealClip(first);
    } catch (message) {
      error = String(message);
    } finally {
      busy = false;
    }
  }
</script>

<dialog class="sheet" bind:this={dialog} tabindex="-1" onclose={() => (exporting.clips = [])} aria-labelledby="export-title">
  {#if clips.length}
    <h2 id="export-title">Export{clips.length > 1 ? ` ${clips.length} clips` : ""}</h2>

    <div class="field" {@attach hint("The sound tracks that go into the copy. With none, it's the picture alone.")}>
      <span class="label">Audio</span>
      <div class="options tracks">
        {#if mixed}
          <button role="checkbox" aria-checked={mix} disabled={busy} onclick={() => (mix = !mix)}>
            <span>{MIX}</span>
          </button>
        {/if}
        {#each names as name}
          <button role="checkbox" aria-checked={!dropped.includes(name)} disabled={busy} onclick={() => toggle(name)}>
            <span>{name}</span>
          </button>
        {/each}
      </div>
    </div>

    {#if count > 1}
      <label
        class="field switch"
        {@attach hint("Saves each track as its own audio file next to the video, named after the track. Editors show file names, not track names.")}
      >
        <span>Separate audio files</span>
        <input type="checkbox" role="switch" checked={separate} disabled={busy} onchange={(e) => setSeparate(e.currentTarget.checked)} />
      </label>
    {/if}

    <div class="field folder">
      <span class="label">Folder</span>
      <span class="path">{folder ?? "Downloads"}</span>
      <button class="plain" aria-label="Browse" {@attach hint("Browse")} disabled={busy} onclick={browse}><BrowseIcon size={17} /></button>
    </div>

    <p class="result" class:failed={error} role="status">
      {#if error}
        {error}
      {:else if busy}
        <progress></progress>
      {:else}
        Original quality
      {/if}
    </p>

    <div class="actions">
      <button onclick={() => dialog.close()}>Cancel</button>
      <!-- svelte-ignore a11y_autofocus -->
      <button class="primary" disabled={busy} onclick={run} autofocus>Export</button>
    </div>
  {/if}
</dialog>

<style>
  dialog {
    width: min(34rem, calc(100vw - 3rem));
  }
  .tracks {
    flex-wrap: wrap;
  }
  .tracks button {
    flex: 0 1 auto;
    max-width: 100%;
  }
  .folder {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    column-gap: 0.75rem;
  }
  .folder .label {
    grid-column: 1 / -1;
  }
  .plain {
    padding: 0.4rem 0.9rem;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: transparent;
  }
  .plain:hover {
    border-color: var(--dim);
  }
  .path {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
