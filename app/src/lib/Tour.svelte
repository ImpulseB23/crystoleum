<script lang="ts">
  import { tick } from "svelte";

  export interface Step {
    /** What to point at. A step without one sits in the middle of the window. */
    target?: string;
    title: string;
    lines: string[];
    /** A shortcut to show with the step. */
    keys?: string;
    /** Brings the target into view before the step shows. */
    before?: () => void;
  }

  interface Props {
    steps: Step[];
    ondone: () => void;
  }
  let { steps, ondone }: Props = $props();

  const GAP = 14;
  let at = $state(0);
  let spot = $state<{ x: number; y: number; w: number; h: number } | null>(null);
  let card = $state<HTMLElement>();
  let place = $state({ x: 0, y: 0 });
  const step = $derived(steps[at]);

  /** Finds the step's target and puts the card beside it, wherever there is room. */
  async function arrange() {
    step.before?.();
    await tick();
    const target = step.target ? document.querySelector(step.target) : null;
    const box = target?.getBoundingClientRect();
    spot = box && box.width ? { x: box.left - 6, y: box.top - 6, w: box.width + 12, h: box.height + 12 } : null;
    await tick();
    if (!card) return;
    const mine = card.getBoundingClientRect();
    const fit = (value: number, size: number, room: number) => Math.max(12, Math.min(value, room - size - 12));
    if (!spot) {
      place = { x: (innerWidth - mine.width) / 2, y: (innerHeight - mine.height) / 2 };
    } else if (spot.x + spot.w + GAP + mine.width <= innerWidth - 12) {
      place = { x: spot.x + spot.w + GAP, y: fit(spot.y, mine.height, innerHeight) };
    } else if (spot.y + spot.h + GAP + mine.height <= innerHeight - 12) {
      place = { x: fit(spot.x, mine.width, innerWidth), y: spot.y + spot.h + GAP };
    } else {
      place = { x: fit(spot.x, mine.width, innerWidth), y: Math.max(12, spot.y - GAP - mine.height) };
    }
  }

  $effect(() => {
    void at;
    arrange();
  });

  function go(by: number) {
    if (at + by >= steps.length) ondone();
    else at = Math.max(0, at + by);
  }
</script>

<svelte:window
  onresize={arrange}
  onkeydown={(event) => {
    if (event.key === "Escape") ondone();
    else if (event.key === "ArrowRight" || event.key === "Enter") go(1);
    else if (event.key === "ArrowLeft") go(-1);
  }}
/>

<div class="tour" role="dialog" aria-modal="true" aria-label="Tour">
  {#if spot}
    <div class="spot" style:left="{spot.x}px" style:top="{spot.y}px" style:width="{spot.w}px" style:height="{spot.h}px"></div>
  {:else}
    <div class="shade"></div>
  {/if}

  <div class="card" bind:this={card} style:left="{place.x}px" style:top="{place.y}px">
    <h2>{step.title}</h2>
    {#each step.lines as line}
      <p>{line}</p>
    {/each}
    {#if step.keys}<kbd>{step.keys}</kbd>{/if}
    <footer>
      <span class="numeric">{at + 1} of {steps.length}</span>
      <button onclick={ondone}>Skip</button>
      {#if at > 0}<button onclick={() => go(-1)}>Back</button>{/if}
      <!-- svelte-ignore a11y_autofocus -->
      <button class="next" onclick={() => go(1)} autofocus>{at === steps.length - 1 ? "Done" : "Next"}</button>
    </footer>
  </div>
</div>

<style>
  .tour {
    position: fixed;
    inset: 0;
    z-index: 30;
  }
  /* The lit area is a hole in a shadow big enough to cover the window. */
  .spot {
    position: absolute;
    border: 1px solid var(--amber);
    border-radius: 12px;
    box-shadow: 0 0 0 200vmax rgb(13 10 16 / 0.72);
    transition:
      left 220ms ease,
      top 220ms ease,
      width 220ms ease,
      height 220ms ease;
  }
  .shade {
    position: absolute;
    inset: 0;
    background: rgb(13 10 16 / 0.72);
  }
  .card {
    position: absolute;
    width: min(20rem, calc(100vw - 24px));
    padding: 1.1rem 1.2rem 1rem;
    border: 1px solid var(--line);
    border-radius: 12px;
    background: var(--surface);
    box-shadow: 0 16px 48px rgb(0 0 0 / 0.5);
    transition:
      left 220ms ease,
      top 220ms ease;
  }
  @media (prefers-reduced-motion: reduce) {
    .spot,
    .card {
      transition: none;
    }
  }
  h2 {
    margin-bottom: 0.45rem;
    font-size: var(--step-1);
    font-weight: 650;
  }
  p {
    color: var(--dim);
    font-size: var(--step--1);
  }
  p + p {
    margin-top: 0.3rem;
  }
  kbd {
    display: inline-block;
    margin-top: 0.7rem;
    padding: 0.15rem 0.5rem;
    border: 1px solid var(--line);
    border-radius: 5px;
    font: inherit;
    font-size: var(--step--1);
  }
  footer {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    margin-top: 1rem;
    font-size: var(--step--1);
  }
  footer span {
    margin-right: auto;
    color: var(--dim);
  }
  footer button {
    padding: 0.4rem 0.8rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: transparent;
  }
  footer button:hover {
    border-color: var(--dim);
  }
  footer .next {
    border-color: var(--amber);
    background: var(--amber);
    color: var(--ink);
    font-weight: 600;
  }
</style>
