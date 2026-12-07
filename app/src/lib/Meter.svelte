<script lang="ts">
  interface Props {
    /** Peak level from 0 (silence) to 1 (full scale). */
    level: number;
    label: string;
  }
  let { level, label }: Props = $props();

  // Loudness is heard in decibels, so the bar is too: empty at -54 dB, full at 0.
  const FLOOR = -54;
  const decibels = $derived(20 * Math.log10(Math.max(level, 1e-4)));
  const filled = $derived(Math.min(1, Math.max(0, 1 - decibels / FLOOR)));
</script>

<div
  class="meter"
  class:hot={decibels > -3}
  role="meter"
  aria-label={label}
  aria-valuemin={FLOOR}
  aria-valuemax={0}
  aria-valuenow={Math.round(Math.max(FLOOR, decibels))}
  aria-valuetext="{Math.round(Math.max(FLOOR, decibels))} dB"
>
  <span style:scale="{filled} 1"></span>
</div>

<style>
  .meter {
    height: 6px;
    border-radius: 3px;
    background: var(--line);
    overflow: hidden;
  }
  span {
    display: block;
    height: 100%;
    background: var(--amber);
    transform-origin: left;
    transition: scale 70ms linear;
  }
  .hot span {
    background: var(--coral);
  }
</style>
