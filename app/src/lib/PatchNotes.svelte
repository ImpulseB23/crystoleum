<script lang="ts">
  import { openChangelog } from "./api";
  import { whatsNew } from "./whatsNew.svelte";

  let dialog: HTMLDialogElement;
  const note = $derived(whatsNew.note);

  $effect(() => {
    if (note) dialog.showModal();
    else if (dialog.open) dialog.close();
  });
</script>

<dialog class="sheet" bind:this={dialog} onclose={() => (whatsNew.note = null)} aria-labelledby="notes-title">
  {#if note}
    <h2 id="notes-title">What's new in <span class="numeric">{note.version}</span></h2>
    <p class="headline">{note.headline}</p>
    <div class="body">
      <ul class="features">
        {#each note.features as feature (feature.title)}
          <li>
            <strong>{feature.title}</strong>
            <span>{feature.body}</span>
          </li>
        {/each}
      </ul>
      {#if note.fixes.length}
        <span class="label">Also in this update</span>
        <ul class="fixes">
          {#each note.fixes as fix (fix)}
            <li>{fix}</li>
          {/each}
        </ul>
      {/if}
    </div>
    <div class="actions">
      <button type="button" onclick={() => openChangelog()}>Full changelog</button>
      <!-- svelte-ignore a11y_autofocus -->
      <button class="primary" type="button" autofocus onclick={() => dialog.close()}>Got it</button>
    </div>
  {/if}
</dialog>

<style>
  dialog {
    width: min(32rem, calc(100vw - 3rem));
    max-height: calc(100vh - 3rem);
  }
  /* The title and the actions stay put; only the list between them scrolls. */
  dialog[open] {
    display: flex;
    flex-direction: column;
  }
  .body {
    min-height: 0;
    margin-bottom: 1.25rem;
    padding-right: 0.5rem;
    overflow-y: auto;
  }
  h2 {
    margin-bottom: 0.3rem;
  }
  .headline {
    margin: 0 0 1.25rem;
    color: var(--dim);
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .features {
    display: grid;
    gap: 0.9rem;
  }
  .features li {
    display: grid;
    gap: 0.15rem;
  }
  .features strong {
    font-weight: 600;
  }
  .features span {
    color: var(--dim);
  }
  .label {
    margin-top: 1.25rem;
  }
  .fixes {
    display: grid;
    gap: 0.35rem;
    padding-left: 1.1rem;
    list-style: disc;
    color: var(--dim);
  }
</style>
