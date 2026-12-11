<script lang="ts">
  import CopyIcon from "@lucide/svelte/icons/copy";
  import DownloadIcon from "@lucide/svelte/icons/download";
  import {
    clock,
    fileSize,
    onShareProgress,
    copyClip,
    exportClip,
    montageClip,
    montageHeight,
    MONTAGE_SIZE_KEY,
    listCodecs,
    sharePlan,
    type ShareInfo,
    type ShareLevel,
    type Codec,
    type Range,
    type Shared,
  } from "./api";
  import { durations, share } from "./clipStore.svelte";

  const LEVEL_KEY = "crystoleum.shareLevel";
  const levels: { value: ShareLevel; label: string }[] = [
    { value: "original", label: "Original" },
    { value: "high", label: "High" },
    { value: "balanced", label: "Balanced" },
    { value: "small", label: "Small" },
    { value: "smallest", label: "Smallest" },
  ];
  const cuts = [15, 30, 60];

  // AV1 makes a smaller file that looks the same, where this computer can encode it.
  const FORMAT_KEY = "crystoleum.shareFormat";
  let av1 = $state(false);
  $effect(() => {
    listCodecs().then((list) => (av1 = list.includes("av1")));
  });
  let format = $state<Codec>(localStorage.getItem(FORMAT_KEY) === "av1" ? "av1" : "h264");
  const codec = $derived<Codec>(av1 ? format : "h264");

  const MONTAGE_KEY = "crystoleum.montage";
  let montage = $state(localStorage.getItem(MONTAGE_KEY) === "on");
  let size = $state(montageHeight());
  $effect(() => {
    localStorage.setItem(MONTAGE_KEY, montage ? "on" : "off");
    localStorage.setItem(MONTAGE_SIZE_KEY, size === null ? "original" : String(size));
    done = null;
  });

  function setFormat(next: Codec) {
    format = next;
    localStorage.setItem(FORMAT_KEY, next);
    done = null;
  }

  let dialog: HTMLDialogElement;
  let level = $state<ShareLevel>(
    levels.find((l) => l.value === localStorage.getItem(LEVEL_KEY))?.value ?? "balanced",
  );
  let last = $state<number | null>(null);
  /** What each level would produce for the current length. */
  let plans = $state<Partial<Record<ShareLevel, ShareInfo>>>({});
  let error = $state<string | null>(null);
  let progress = $state<number | null>(null);
  let done = $state<{ copy: Shared; text: string } | null>(null);

  const clip = $derived(share.clip);
  const length = $derived(clip ? durations[clip.path] : undefined);
  const info = $derived(plans[level]);
  // A part picked in the player wins; otherwise the whole clip or its last few seconds.
  const range = $derived.by((): Range | null => {
    if (share.range) return share.range;
    if (last === null || length === undefined) return null;
    return [Math.max(0, length - last), length];
  });

  $effect(() => {
    if (clip) {
      last = null;
      done = null;
      error = null;
      progress = null;
      dialog.showModal();
      // Otherwise the first option takes the focus ring and looks picked as well.
      dialog.focus();
    } else if (dialog.open) {
      dialog.close();
    }
  });

  $effect(() => {
    if (!clip) return;
    const request = { path: clip.path, range, codec };
    plans = {};
    error = null;
    for (const { value } of levels) {
      sharePlan(request.path, value, request.range, request.codec).then(
        (plan) => {
          const current = share.clip?.path === request.path && range === request.range && codec === request.codec;
          if (current) plans[value] = plan;
        },
        (message) => (error = String(message)),
      );
    }
  });

  $effect(() => {
    const stop = onShareProgress((fraction) => {
      if (progress !== null) progress = fraction;
    });
    return () => void stop.then((unlisten) => unlisten());
  });

  function pick(next: ShareLevel) {
    level = next;
    localStorage.setItem(LEVEL_KEY, next);
    done = null;
  }

  function cut(seconds: number | null) {
    last = seconds;
    done = null;
  }

  // The tracks of a clip that also has the mix of them can be left out one by one.
  const tracked = $derived(!!clip && clip.mixed && clip.tracks.length > 1);
  let heard = $state<boolean[]>([]);
  $effect(() => {
    heard = clip ? clip.tracks.map(() => true) : [];
  });
  const custom = $derived(tracked && heard.some((on) => !on));
  const silent = $derived(tracked && heard.every((on) => !on));

  type Destination = "clipboard" | "downloads";

  async function run(destination: Destination) {
    if (!clip) return;
    progress = 0;
    error = null;
    try {
      const download = destination === "downloads";
      const kept = custom ? heard.map((on) => (on ? 1 : 0)) : undefined;
      const copy = montage
        ? await montageClip(clip.path, range, download, size, kept)
        : await exportClip(clip.path, level, range, codec, download, kept);
      if (destination === "clipboard") await copyClip(copy.path);
      done = { copy, text: destination === "clipboard" ? "Copied to clipboard" : "Saved to Downloads" };
    } catch (message) {
      error = String(message);
    } finally {
      progress = null;
    }
  }
</script>

<dialog class="sheet" bind:this={dialog} tabindex="-1" onclose={() => (share.clip = null)} aria-labelledby="share-title">
  {#if clip}
    <h2 id="share-title">Share</h2>

    <label class="field switch">
      <span>Montage look</span>
      <input type="checkbox" role="switch" bind:checked={montage} disabled={progress !== null} />
    </label>

    {#if montage && plans.original && plans.original.height > 1080}
      <div class="field">
        <span class="label">Resolution</span>
        <div class="options" role="radiogroup" aria-label="Resolution">
          <button role="radio" aria-checked={size === 1080} disabled={progress !== null} onclick={() => (size = 1080)}>
            <span>1080p</span>
          </button>
          <button role="radio" aria-checked={size === null} disabled={progress !== null} onclick={() => (size = null)}>
            <span class="numeric">{plans.original.height}p</span>
          </button>
        </div>
      </div>
    {/if}

    {#if !montage}
    <div class="field">
      <span class="label">Compression</span>
      <div class="options" role="radiogroup" aria-label="Compression">
        {#each levels as l}
          {@const plan = plans[l.value]}
          <button role="radio" aria-checked={level === l.value} disabled={progress !== null} onclick={() => pick(l.value)}>
            <span>{l.label}</span>
            <small class="numeric">{plan ? fileSize(plan.bytes) : " "}</small>
          </button>
        {/each}
      </div>
    </div>

    {/if}

    <div class="field">
      <span class="label">Length</span>
      {#if share.range}
        <p class="numeric">Selection, {clock(share.range[1] - share.range[0])}</p>
      {:else}
      <div class="options" role="radiogroup" aria-label="Length">
        <button role="radio" aria-checked={last === null} disabled={progress !== null} onclick={() => cut(null)}>
          <span class="numeric">Full{length === undefined ? "" : ` (${clock(length)})`}</span>
        </button>
        {#each cuts.filter((c) => length !== undefined && c < length - 1) as seconds}
          <button role="radio" aria-checked={last === seconds} disabled={progress !== null} onclick={() => cut(seconds)}>
            <span class="numeric">Last {seconds} s</span>
          </button>
        {/each}
      </div>
      {/if}
    </div>

    {#if tracked}
      <div class="field">
        <span class="label">Audio</span>
        <div class="options tracks">
          {#each clip.tracks as name, track}
            <button
              role="checkbox"
              aria-checked={heard[track]}
              disabled={progress !== null}
              onclick={() => {
                heard[track] = !heard[track];
                done = null;
              }}
            >
              <span>{name}</span>
            </button>
          {/each}
        </div>
      </div>
    {/if}

    {#if av1 && !montage}
      <div class="field">
        <span class="label">Format</span>
        <div class="options" role="radiogroup" aria-label="Format">
          <button role="radio" aria-checked={codec === "h264"} disabled={progress !== null} onclick={() => setFormat("h264")}>
            <span>H.264</span>
            <small>Plays everywhere</small>
          </button>
          <button role="radio" aria-checked={codec === "av1"} disabled={progress !== null} onclick={() => setFormat("av1")}>
            <span>AV1</span>
            <small>Smaller</small>
          </button>
        </div>
      </div>
    {/if}

    <p class="result" class:failed={error} role="status">
      {#if error}
        {error}
      {:else if done}
        {done.text}, <span class="numeric">{fileSize(done.copy.bytes)}</span>
      {:else if progress !== null}
        <progress value={progress} max="1"></progress>
      {:else if info}
        {#if montage && plans.original}
          <span class="numeric">{Math.min(size ?? Infinity, plans.original.height)}p, {Math.min(plans.original.fps, 60)} fps, {clock(info.seconds)}</span>
        {:else}
          <span class="numeric">{info.height}p, {info.fps} fps, {clock(info.seconds)}</span>
        {/if}
      {/if}
    </p>

    <div class="actions">
      <button onclick={() => dialog.close()}>{done ? "Done" : "Cancel"}</button>
      <button
        class="icon"
        aria-label="Download"
        title="Download"
        disabled={!info || silent || progress !== null}
        onclick={() => run("downloads")}
      >
        <DownloadIcon size={17} />
      </button>
      <!-- svelte-ignore a11y_autofocus -->
      <button
        class="icon primary"
        aria-label="Copy"
        title="Copy"
        disabled={!info || silent || progress !== null}
        onclick={() => run("clipboard")}
        autofocus
      >
        <CopyIcon size={17} />
      </button>
    </div>
  {/if}
</dialog>

<style>
  dialog {
    width: min(34rem, calc(100vw - 3rem));
  }
  .switch {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  .tracks {
    flex-wrap: wrap;
  }
  .tracks button {
    flex: 0 1 auto;
    max-width: 100%;
  }
  .tracks span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 100%;
  }

</style>
