<script lang="ts">
  import CheckIcon from "@lucide/svelte/icons/check";
  import { menu, type MenuItem } from "./menu.svelte";

  const EDGE = 6;

  let element = $state<HTMLElement>();
  let place = $state({ x: 0, y: 0 });

  $effect(() => {
    if (!element) return;
    const at = menu.at;
    if (!at) {
      if (element.matches(":popover-open")) element.hidePopover();
      return;
    }
    // Shown first: it has no size to keep inside the window until it is.
    if (!element.matches(":popover-open")) element.showPopover();
    const box = element.getBoundingClientRect();
    place = {
      x: Math.max(EDGE, Math.min(at.x, innerWidth - box.width - EDGE)),
      y: Math.max(EDGE, Math.min(at.y, innerHeight - box.height - EDGE)),
    };
    element.focus();
  });

  function close() {
    menu.at = null;
  }

  function pick(item: MenuItem) {
    close();
    item.action();
  }

  function key(event: KeyboardEvent) {
    const items = [...element!.querySelectorAll<HTMLElement>("[role^=menuitem]:not(:disabled)")];
    if (!items.length) return;
    const current = items.indexOf(document.activeElement as HTMLElement);
    let next: number;
    if (event.key === "ArrowDown") next = (current + 1) % items.length;
    else if (event.key === "ArrowUp") next = (current <= 0 ? items.length : current) - 1;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = items.length - 1;
    else return;
    event.preventDefault();
    items[next].focus();
  }
</script>

<svelte:window onblur={close} onresize={close} />

<div
  bind:this={element}
  class="menu"
  popover="auto"
  role="menu"
  tabindex="-1"
  style:left="{place.x}px"
  style:top="{place.y}px"
  ontoggle={(event) => {
    if (event.newState === "closed") close();
  }}
  onkeydown={key}
>
  {#each menu.items as item}
    {#if item === "separator"}
      <hr />
    {:else}
      <button
        role={item.checked === undefined ? "menuitem" : "menuitemradio"}
        aria-checked={item.checked}
        disabled={item.disabled}
        onclick={() => pick(item)}
      >
        <span class="icon">
          {#if item.checked}<CheckIcon size={14} />{:else if item.icon}<item.icon size={14} />{/if}
        </span>
        <span class="label">{item.label}</span>
        {#if item.hint}<kbd>{item.hint}</kbd>{/if}
      </button>
    {/if}
  {/each}
</div>

<style>
  .menu {
    position: fixed;
    inset: auto;
    margin: 0;
    min-width: 11rem;
    padding: 4px;
    border: 1px solid var(--line);
    border-radius: 9px;
    background: var(--raised);
    color: var(--bone);
    box-shadow: 0 10px 30px rgb(0 0 0 / 0.5);
    outline: 0;
    max-height: calc(100vh - 12px);
    overflow-y: auto;
  }
  .menu:popover-open {
    display: flex;
    flex-direction: column;
    animation: appear 90ms ease-out;
  }
  @keyframes appear {
    from {
      opacity: 0;
      scale: 0.97;
    }
  }
  button {
    flex: none;
    display: flex;
    align-items: center;
    gap: 0.55rem;
    padding: 0.42rem 0.6rem;
    border: 0;
    border-radius: 5px;
    background: transparent;
    text-align: left;
    font-size: var(--step--1);
    white-space: nowrap;
    outline: 0;
  }
  button:hover:not(:disabled),
  button:focus-visible {
    background: var(--line);
  }
  button:disabled {
    opacity: 0.4;
    cursor: default;
  }
  .icon {
    display: flex;
    flex: none;
    width: 14px;
    color: var(--dim);
  }
  .label {
    flex: 1;
  }
  kbd {
    margin-left: 1.25rem;
    font: inherit;
    color: var(--dim);
  }
  hr {
    margin: 4px 6px;
    border: 0;
    border-top: 1px solid var(--line);
  }
  @media (prefers-reduced-motion: reduce) {
    .menu:popover-open {
      animation: none;
    }
  }
</style>
