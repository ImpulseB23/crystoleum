<script lang="ts">
  import ContextMenu from "$lib/ContextMenu.svelte";
  import Hint from "$lib/Hint.svelte";

  let { children } = $props();
</script>

<!-- The web view's own menu never shows: what can be right-clicked opens the app's. -->
<svelte:window oncontextmenu={(event) => event.preventDefault()} />

{@render children()}
<ContextMenu />
<Hint />
