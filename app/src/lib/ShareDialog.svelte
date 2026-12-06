<script lang="ts">
  import { clock, fileSize, onShareProgress, revealClip, shareClip, sharePlan, type ShareInfo, type Shared } from "./api";
  import { durations, share } from "./clipStore.svelte";

  const SIZE_KEY = "iterum.shareSize";
  // Upload limits: Discord is 20 MB, 50 MB with Nitro Basic and 500 MB with Nitro.
  const sizes = [
    { megabytes: 10, tag: "" },
    { megabytes: 20, tag: "Discord" },
    { megabytes: 50, tag: "Nitro Basic" },
    { megabytes: 500, tag: "Nitro" },
  ];
  const cuts = [15, 30, 60];

  let dialog: HTMLDialogElement;
  let megabytes = $state(Number(localStorage.getItem(SIZE_KEY)) || 20);
  let last = $state<number | null>(null);
  let info = $state<ShareInfo | null>(null);
  let error = $state<string | null>(null);
  let progress = $state<number | null>(null);
  let done = $state<Shared | null>(null);

  const clip = $derived(share.clip);
  const length = $derived(clip ? durations[clip.path] : undefined);

  $effect(() => {
    if (clip) {
      last = null;
      done = null;
      error = null;
      progress = null;
      dialog.showModal();
    } else if (dialog.open) {
      dialog.close();
    }
  });

  // Works out what the copy would be whenever the choices change.
  $effect(() => {
    if (!clip) return;
    const request = { path: clip.path, megabytes, last };
    info = null;
    error = null;
    sharePlan(request.path, request.megabytes, request.last).then(
      (plan) => {
        if (clip?.path === request.path && megabytes === request.megabytes && last === request.last) info = plan;
      },
      (message) => (error = String(message)),
    );
  });

  $effect(() => {
    const stop = onShareProgress((fraction) => {
      if (progress !== null) progress = fraction;
    });
    return () => void stop.then((unlisten) => unlisten());
  });

  function pick(size: number) {
    megabytes = size;
    localStorage.setItem(SIZE_KEY, String(size));
    done = null;
  }

  async function run() {
    if (!clip) return;
    progress = 0;
    error = null;
    try {
      done = await shareClip(clip.path, megabytes, last);
    } catch (message) {
      error = String(message);
    } finally {
      progress = null;
    }
  }
</script>

<dialog bind:this={dialog} onclose={() => (share.clip = null)} aria-labelledby="share-title">
  {#if clip}
    <h2 id="share-title">Share</h2>

    <div class="field">
      <span class="label">Size limit</span>
      <div class="options" role="radiogroup" aria-label="Size limit">
        {#each sizes as size}
          <button
            role="radio"
            aria-checked={megabytes === size.megabytes}
            disabled={progress !== null}
            onclick={() => pick(size.megabytes)}
          >
            <span class="numeric">{size.megabytes} MB</span>
            {#if size.tag}<small>{size.tag}</small>{/if}
          </button>
        {/each}
      </div>
    </div>

    <div class="field">
      <span class="label">Length</span>
      <div class="options" role="radiogroup" aria-label="Length">
        <button role="radio" aria-checked={last === null} disabled={progress !== null} onclick={() => ((last = null), (done = null))}>
          <span class="numeric">Full{length === undefined ? "" : ` (${clock(length)})`}</span>
        </button>
        {#each cuts.filter((c) => length !== undefined && c < length - 1) as cut}
          <button role="radio" aria-checked={last === cut} disabled={progress !== null} onclick={() => ((last = cut), (done = null))}>
            <span class="numeric">Last {cut} s</span>
          </button>
        {/each}
      </div>
    </div>

    <p class="result" class:failed={error} role="status">
      {#if error}
        {error}
      {:else if done}
        Copied to clipboard, <span class="numeric">{fileSize(done.bytes)}</span>
      {:else if progress !== null}
        <progress value={progress} max="1"></progress>
      {:else if info?.copy}
        Already fits, no re-encode
      {:else if info}
        <span class="numeric">{info.height}p, {info.fps} fps, {clock(info.seconds)}</span>
      {/if}
    </p>

    <div class="actions">
      {#if done}
        <button onclick={() => done && revealClip(done.path)}>Show in folder</button>
      {/if}
      <button onclick={() => dialog.close()}>{done ? "Done" : "Cancel"}</button>
      {#if !done}
        <button class="primary" disabled={!info || progress !== null} onclick={run}>Copy to clipboard</button>
      {/if}
    </div>
  {/if}
</dialog>

<style>
  dialog {
    width: min(30rem, calc(100vw - 3rem));
    padding: 1.5rem;
    border: 1px solid var(--line);
    border-radius: 12px;
    background: var(--surface);
    color: var(--bone);
  }
  dialog::backdrop {
    background: rgb(13 10 16 / 0.7);
  }

  h2 {
    margin-bottom: 1.1rem;
    font-size: var(--step-2);
    font-weight: 600;
  }

  .field {
    margin-bottom: 1rem;
  }
  .label {
    display: block;
    margin-bottom: 0.4rem;
    font-size: var(--step--1);
    color: var(--dim);
  }
  .options {
    display: flex;
    gap: 0.5rem;
  }
  .options button {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    padding: 0.5rem 0.7rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: transparent;
    white-space: nowrap;
  }
  .options button[aria-checked="true"] {
    border-color: var(--amber);
    background: var(--raised);
  }
  .options small {
    font-size: var(--step--1);
    color: var(--dim);
  }

  .result {
    min-height: 1.6rem;
    margin: 1.25rem 0;
  }
  .result.failed {
    color: var(--coral);
  }
  progress {
    width: 100%;
    height: 6px;
    accent-color: var(--amber);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 0.5rem;
  }
  .actions button {
    padding: 0.5rem 1rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: transparent;
  }
  .actions .primary {
    border-color: var(--amber);
    background: var(--amber);
    color: var(--ink);
    font-weight: 600;
  }
  button:disabled {
    opacity: 0.5;
    cursor: default;
  }
</style>
