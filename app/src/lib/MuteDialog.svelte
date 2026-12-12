<script lang="ts">
  let { open = $bindable(), onconfirm }: { open: boolean; onconfirm: () => void } = $props();

  let dialog: HTMLDialogElement;

  $effect(() => {
    if (open) dialog.showModal();
    else if (dialog.open) dialog.close();
  });

  function mute() {
    dialog.close();
    onconfirm();
  }
</script>

<dialog class="sheet" bind:this={dialog} onclose={() => (open = false)} aria-labelledby="mute-title">
  <h2 id="mute-title">Mute desktop audio?</h2>
  <div class="actions">
    <button type="button" onclick={() => dialog.close()}>Cancel</button>
    <button class="primary" type="button" onclick={mute}>Mute</button>
  </div>
</dialog>

<style>
  dialog {
    width: min(22rem, calc(100vw - 3rem));
  }
</style>
