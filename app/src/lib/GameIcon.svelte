<script lang="ts">
  import GamepadIcon from "@lucide/svelte/icons/gamepad-2";
  import { gameIcon } from "./api";

  interface Props {
    name: string;
    size?: number;
  }
  let { name, size = 16 }: Props = $props();

  let url = $state<string | null>(null);
  $effect(() => {
    url = null;
    const wanted = name;
    gameIcon(wanted).then(
      (found) => {
        if (wanted === name) url = found;
      },
      () => {},
    );
  });
</script>

{#if url}
  <img src={url} alt="" width={size} height={size} draggable="false" />
{:else}
  <GamepadIcon {size} />
{/if}

<style>
  img {
    flex: none;
    border-radius: 3px;
    object-fit: contain;
  }
</style>
