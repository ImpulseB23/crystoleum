<script lang="ts">
  import { renameClip } from "./api";
  import { library, rename } from "./clipStore.svelte";

  let dialog: HTMLDialogElement;
  let name = $state("");
  let error = $state<string | null>(null);

  const clip = $derived(rename.clip);

  $effect(() => {
    if (clip) {
      name = clip.name;
      error = null;
      dialog.showModal();
    } else if (dialog.open) {
      dialog.close();
    }
  });

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (!clip) return;
    try {
      await renameClip(clip.path, name);
      library.version++;
      dialog.close();
    } catch (message) {
      error = String(message);
    }
  }
</script>

<dialog class="sheet" bind:this={dialog} onclose={() => (rename.clip = null)} aria-labelledby="rename-title">
  <form onsubmit={save}>
    <h2 id="rename-title">Rename</h2>
    <!-- svelte-ignore a11y_autofocus -->
    <input type="text" aria-label="Name" bind:value={name} spellcheck="false" autofocus />
    <p class="error" role="alert">{error ?? ""}</p>
    <div class="actions">
      <button type="button" onclick={() => dialog.close()}>Cancel</button>
      <button class="primary" type="submit" disabled={!name.trim() || name === clip?.name}>Rename</button>
    </div>
  </form>
</dialog>

<style>
  dialog {
    width: min(28rem, calc(100vw - 3rem));
  }
  input {
    width: 100%;
    padding: 0.5rem 0.7rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--ink);
    user-select: text;
    -webkit-user-select: text;
  }
  .error {
    min-height: 1.4rem;
    margin: 0.5rem 0 0.75rem;
    font-size: var(--step--1);
    color: var(--coral);
  }
</style>
