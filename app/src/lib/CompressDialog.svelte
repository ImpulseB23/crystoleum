<script lang="ts">
  import { compressClip, fileSize, listCodecs, onShareProgress, sharePlan, type Codec, type ShareLevel } from "./api";
  import { compress, library, picking, selected } from "./clipStore.svelte";

  const LEVEL_KEY = "crystoleum.compressLevel";
  const FORMAT_KEY = "crystoleum.compressFormat";
  const levels: { value: ShareLevel; label: string }[] = [
    { value: "high", label: "High" },
    { value: "balanced", label: "Balanced" },
    { value: "small", label: "Small" },
    { value: "smallest", label: "Smallest" },
  ];

  let av1 = $state(false);
  $effect(() => {
    listCodecs().then((list) => (av1 = list.includes("av1")));
  });
  let format = $state<Codec>(localStorage.getItem(FORMAT_KEY) === "av1" ? "av1" : "h264");
  const codec = $derived<Codec>(av1 ? format : "h264");

  let dialog: HTMLDialogElement;
  let level = $state<ShareLevel>(
    levels.find((l) => l.value === localStorage.getItem(LEVEL_KEY))?.value ?? "balanced",
  );
  /** Size each clip would come out at, by level then path. */
  let sizes = $state<Partial<Record<ShareLevel, Record<string, number>>>>({});
  let error = $state<string | null>(null);
  /** Clips finished plus the share of the one in progress, while compressing. */
  let progress = $state<number | null>(null);
  let saved = $state<number | null>(null);

  const clips = $derived(compress.clips);
  const before = $derived(clips.reduce((sum, clip) => sum + clip.bytes, 0));

  /** What a level would leave, counting clips it can't shrink at their present size. */
  function after(value: ShareLevel): number | null {
    const planned = sizes[value];
    if (!planned || clips.some((clip) => planned[clip.path] === undefined)) return null;
    return clips.reduce((sum, clip) => sum + Math.min(clip.bytes, planned[clip.path]), 0);
  }
  /** The clips a level would actually make smaller. */
  const worth = (value: ShareLevel) => clips.filter((clip) => (sizes[value]?.[clip.path] ?? Infinity) < clip.bytes);

  const total = $derived(after(level));
  const targets = $derived(worth(level));

  $effect(() => {
    if (clips.length) {
      error = null;
      progress = null;
      saved = null;
      dialog.showModal();
      dialog.focus();
    } else if (dialog.open) {
      dialog.close();
    }
  });

  $effect(() => {
    const request = { clips, codec };
    sizes = {};
    for (const { value } of levels) {
      for (const clip of request.clips) {
        sharePlan(clip.path, value, null, request.codec).then(
          (plan) => {
            if (compress.clips !== request.clips || codec !== request.codec) return;
            (sizes[value] ??= {})[clip.path] = plan.copy ? clip.bytes : plan.bytes;
          },
          (message) => (error = String(message)),
        );
      }
    }
  });

  $effect(() => {
    const stop = onShareProgress((fraction) => {
      if (progress !== null) progress = Math.floor(progress) + Math.min(fraction, 0.999);
    });
    return () => void stop.then((unlisten) => unlisten());
  });

  function pick(next: ShareLevel) {
    level = next;
    localStorage.setItem(LEVEL_KEY, next);
  }

  function setFormat(next: Codec) {
    format = next;
    localStorage.setItem(FORMAT_KEY, next);
  }

  async function run() {
    const work = targets;
    progress = 0;
    error = null;
    let freed = 0;
    try {
      for (const [done, clip] of work.entries()) {
        progress = done;
        freed += clip.bytes - (await compressClip(clip.path, level, codec));
      }
      saved = freed;
      selected.clear();
      picking.on = false;
    } catch (message) {
      error = String(message);
    } finally {
      progress = null;
      library.version++;
    }
  }
</script>

<dialog class="sheet" bind:this={dialog} tabindex="-1" onclose={() => (compress.clips = [])} aria-labelledby="compress-title">
  {#if clips.length}
    <h2 id="compress-title">Compress{clips.length > 1 ? ` ${clips.length} clips` : ""}</h2>

    <div class="field">
      <span class="label">Compression</span>
      <div class="options" role="radiogroup" aria-label="Compression">
        {#each levels as l}
          {@const size = after(l.value)}
          <button
            role="radio"
            aria-checked={level === l.value}
            disabled={progress !== null || saved !== null}
            onclick={() => pick(l.value)}
          >
            <span>{l.label}</span>
            <small class="numeric">{size === null ? " " : fileSize(size)}</small>
          </button>
        {/each}
      </div>
    </div>

    {#if av1}
      <div class="field">
        <span class="label">Format</span>
        <div class="options" role="radiogroup" aria-label="Format">
          <button
            role="radio"
            aria-checked={codec === "h264"}
            disabled={progress !== null || saved !== null}
            onclick={() => setFormat("h264")}
          >
            <span>H.264</span>
            <small>Plays everywhere</small>
          </button>
          <button
            role="radio"
            aria-checked={codec === "av1"}
            disabled={progress !== null || saved !== null}
            onclick={() => setFormat("av1")}
          >
            <span>AV1</span>
            <small>Smaller</small>
          </button>
        </div>
      </div>
    {/if}

    <p class="result" class:failed={error} role="status">
      {#if error}
        {error}
      {:else if saved !== null}
        <span class="numeric">{fileSize(saved)} freed</span>
      {:else if progress !== null}
        <progress value={progress} max={targets.length}></progress>
      {:else if total !== null && !targets.length}
        Already this small
      {:else if total !== null}
        <span class="numeric">{fileSize(before)} to {fileSize(total)}</span>
      {/if}
    </p>
    <p class="note">Originals go to the Recycle Bin</p>

    <div class="actions">
      <button onclick={() => dialog.close()}>{saved !== null ? "Done" : "Cancel"}</button>
      {#if saved === null}
        <!-- svelte-ignore a11y_autofocus -->
        <button class="primary" disabled={!targets.length || progress !== null} onclick={run} autofocus>Compress</button>
      {/if}
    </div>
  {/if}
</dialog>

<style>
  dialog {
    width: min(34rem, calc(100vw - 3rem));
  }
  .note {
    margin: -0.75rem 0 1.25rem;
    font-size: var(--step--1);
    color: var(--dim);
  }
</style>
