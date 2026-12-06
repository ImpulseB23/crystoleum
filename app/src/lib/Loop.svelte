<script lang="ts">
  import { clock } from "./api";

  interface Props {
    seconds: number;
    /** How much is held right now; grows to `seconds` after capture starts. */
    buffered: number;
    capturing: boolean;
    recording: boolean;
    busy: boolean;
    onsave: () => void;
  }
  let { seconds, buffered, capturing, recording, busy, onsave }: Props = $props();

  const held = $derived(Math.min(buffered, seconds));

  // One tick per ten seconds of buffer, capped so long buffers stay readable.
  const ticks = $derived(Math.min(72, Math.max(6, Math.round(seconds / 10))));
  const marks = $derived(
    Array.from({ length: ticks }, (_, i) => {
      const angle = (i / ticks) * Math.PI * 2 - Math.PI / 2;
      const major = i % 6 === 0;
      const inner = major ? 132 : 138;
      return {
        x1: 160 + Math.cos(angle) * inner,
        y1: 160 + Math.sin(angle) * inner,
        x2: 160 + Math.cos(angle) * 148,
        y2: 160 + Math.sin(angle) * 148,
        major,
        // Ticks light up clockwise as the buffer fills.
        held: i < Math.round((held / seconds) * ticks),
      };
    }),
  );
</script>

<div class="loop" class:off={!capturing} class:recording>
  <svg viewBox="0 0 320 320" aria-hidden="true">
    <circle class="track" cx="160" cy="160" r="148" />
    {#each marks as m}
      <line class:major={m.major} class:held={m.held} x1={m.x1} y1={m.y1} x2={m.x2} y2={m.y2} />
    {/each}
    {#if capturing}
      <g class="head">
        <circle cx="160" cy="12" r="5" />
      </g>
    {/if}
  </svg>

  <button class="save" disabled={!capturing || busy} onclick={onsave}>
    {#if capturing}
      <span class="verb">Save the last</span>
      <span class="length numeric">{clock(held)}</span>
      {#if held < seconds - 1}
        <span class="of numeric">filling to {clock(seconds)}</span>
      {/if}
    {:else}
      <span class="verb">Instant replay is off</span>
    {/if}
  </button>
</div>

<style>
  .loop {
    position: relative;
    width: min(100%, 300px);
    aspect-ratio: 1;
    margin: 0 auto;
  }

  svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }

  .track {
    fill: none;
    stroke: var(--line);
    stroke-width: 1;
  }

  line {
    stroke: var(--dim);
    stroke-width: 2;
    stroke-linecap: round;
    opacity: 0.3;
    transition:
      stroke 300ms,
      opacity 300ms;
  }
  line.held {
    stroke: var(--amber);
    opacity: 0.55;
  }
  line.held.major {
    opacity: 1;
  }

  .head {
    fill: var(--amber);
    transform-origin: 160px 160px;
    animation: orbit 12s linear infinite;
  }
  .recording .head {
    fill: var(--coral);
  }

  .of {
    margin-top: 0.3rem;
    font-size: var(--step--1);
    color: var(--dim);
  }

  .save {
    position: absolute;
    inset: 13%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 2px;
    border: 1px solid var(--line);
    border-radius: 50%;
    background: var(--surface);
    transition:
      background 120ms,
      transform 120ms;
  }
  .save:hover:not(:disabled) {
    background: var(--raised);
  }
  .save:active:not(:disabled) {
    transform: scale(0.98);
  }
  .save:disabled {
    cursor: default;
    color: var(--dim);
  }

  .verb {
    font-size: var(--step-0);
    color: var(--dim);
  }
  .length {
    font-size: 3.5rem;
    font-weight: 650;
    font-variation-settings: "wdth" 82;
    line-height: 1;
    letter-spacing: -0.02em;
  }

  @keyframes orbit {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .head {
      animation: none;
    }
  }
</style>
