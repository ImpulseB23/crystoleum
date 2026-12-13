<script lang="ts">
  import { shown } from "./hints.svelte";

  const GAP = 6;
  const EDGE = 8;

  let element: HTMLElement;
  let place = $state({ x: 0, y: 0 });

  function close() {
    shown.anchor = null;
  }

  $effect(() => {
    const anchor = shown.anchor;
    if (!anchor) {
      element.hidePopover();
      return;
    }
    element.showPopover();
    const from = anchor.getBoundingClientRect();
    const box = element.getBoundingClientRect();
    const below = from.bottom + GAP;
    place = {
      x: Math.max(EDGE, Math.min(from.left, innerWidth - box.width - EDGE)),
      y: below + box.height > innerHeight - EDGE ? from.top - box.height - GAP : below,
    };
  });
</script>

<svelte:window
  onblur={close}
  onresize={close}
  onscrollcapture={close}
  onkeydown={(event) => {
    if (event.key === "Escape") close();
  }}
/>

<div bind:this={element} class="hint" popover="manual" role="tooltip" style:left="{place.x}px" style:top="{place.y}px">
  {shown.text}
</div>

<style>
  .hint {
    position: fixed;
    inset: auto;
    margin: 0;
    max-width: 19rem;
    padding: 0.5rem 0.7rem;
    border: 1px solid var(--line);
    border-radius: 7px;
    background: var(--raised);
    color: var(--bone);
    font-size: var(--step--1);
    font-weight: 400;
    line-height: 1.4;
    box-shadow: 0 8px 24px rgb(0 0 0 / 0.45);
    pointer-events: none;
  }
  .hint:popover-open {
    animation: appear 90ms ease-out;
  }
  @keyframes appear {
    from {
      opacity: 0;
    }
  }
</style>
