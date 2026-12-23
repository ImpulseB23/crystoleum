<script lang="ts">
  import { updates } from "./updates.svelte";

  const installing = $derived(updates.status === "installing");
  const shown = $derived(updates.launch && (installing || updates.status === "downloading"));
</script>

{#if shown}
  <div class="updating" role="status">
    <h2>Updating Crystoleum</h2>
    <p class="numeric">
      {#if installing}
        Installing {updates.version}
      {:else}
        Downloading {updates.version}, {Math.round(updates.progress * 100)}%
      {/if}
    </p>
    <progress value={installing ? 1 : updates.progress} max="1"></progress>
  </div>
{/if}

<style>
  .updating {
    position: fixed;
    inset: var(--titlebar) 0 0;
    z-index: 20;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 0.6rem;
    background: var(--ink);
  }
  h2 {
    font-size: var(--step-2);
    font-weight: 600;
  }
  p {
    color: var(--dim);
  }
  progress {
    width: min(18rem, 70vw);
    height: 6px;
    margin-top: 0.6rem;
    accent-color: var(--amber);
  }
</style>
