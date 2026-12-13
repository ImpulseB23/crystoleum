<script lang="ts">
  import { hint } from "./hints.svelte";
  interface Props {
    label: string;
    /** What the knob changes, shown on hover. */
    help?: string;
    stops: readonly number[];
    value: number;
    /** What a stop reads as in the middle of the knob. */
    format: (value: number) => string;
    /** The small line under it, such as a unit. */
    detail: (value: number) => string;
    /** A stop to mark on the scale. */
    mark?: number;
    disabled?: boolean;
    /** The stop under the pointer while turning, or null once it's let go. */
    oninput?: (value: number | null) => void;
    /** Called when the knob settles on a new stop. */
    onchange: (value: number) => void;
  }
  let { label, help, stops, value, format, detail, mark, disabled = false, oninput, onchange }: Props = $props();

  // The same three-quarter sweep as the replay dial, open at the bottom.
  const CENTER = 60;
  const RADIUS = 46;
  const START = 135;
  const SWEEP = 270;

  let preview = $state<number | null>(null);
  /** The stop last handed to the app, shown until the app reports it back. */
  let sent = $state<number | null>(null);
  let dragging = $state(false);
  let settle: ReturnType<typeof setTimeout> | undefined;

  function nearest(target: number): number {
    let best = 0;
    for (let i = 1; i < stops.length; i++) {
      if (Math.abs(stops[i] - target) < Math.abs(stops[best] - target)) best = i;
    }
    return best;
  }

  const index = $derived(nearest(preview ?? value));
  const shown = $derived(stops[index]);
  const angleOf = (i: number) => START + (SWEEP * i) / Math.max(1, stops.length - 1);

  function point(degrees: number, radius = RADIUS) {
    const radians = (degrees * Math.PI) / 180;
    return { x: CENTER + Math.cos(radians) * radius, y: CENTER + Math.sin(radians) * radius };
  }

  function arc(from: number, to: number): string {
    const a = point(from);
    const b = point(to);
    return `M ${a.x} ${a.y} A ${RADIUS} ${RADIUS} 0 ${to - from > 180 ? 1 : 0} 1 ${b.x} ${b.y}`;
  }

  const handle = $derived(point(angleOf(index)));
  // A tick per stop while they fit; a long scale gets an even ruler instead.
  const ticks = $derived.by(() => {
    const count = stops.length <= 9 ? stops.length : 19;
    return Array.from({ length: count }, (_, i) => {
      const angle = START + (SWEEP * i) / (count - 1);
      return { outer: point(angle, RADIUS - 6), inner: point(angle, RADIUS - 11), lit: angle <= angleOf(index) + 0.01 };
    });
  });
  const marked = $derived(mark === undefined ? null : point(angleOf(nearest(mark)), RADIUS + 8));

  $effect(() => {
    if (sent !== null && value === sent) {
      sent = null;
      preview = null;
    }
  });

  function indexAt(event: PointerEvent, element: Element): number {
    const box = element.getBoundingClientRect();
    const dx = event.clientX - (box.left + box.width / 2);
    const dy = event.clientY - (box.top + box.height / 2);
    let turn = ((Math.atan2(dy, dx) * 180) / Math.PI - START + 360) % 360;
    if (turn > SWEEP) turn = turn < SWEEP + (360 - SWEEP) / 2 ? SWEEP : 0;
    return Math.round((turn / SWEEP) * (stops.length - 1));
  }

  function turn(next: number) {
    sent = null;
    preview = next;
    oninput?.(next);
  }

  function apply() {
    clearTimeout(settle);
    oninput?.(null);
    if (preview === null || preview === value) {
      preview = null;
      return;
    }
    sent = preview;
    onchange(preview);
    // If the app turns the change down, the value never arrives: fall back to what it has.
    settle = setTimeout(() => {
      sent = null;
      preview = null;
    }, 1500);
  }

  function down(event: PointerEvent) {
    if (disabled || event.button !== 0) return;
    const knob = event.currentTarget as HTMLElement;
    knob.setPointerCapture(event.pointerId);
    dragging = true;
    turn(stops[indexAt(event, knob)]);
  }

  function move(event: PointerEvent) {
    if (dragging) turn(stops[indexAt(event, event.currentTarget as HTMLElement)]);
  }

  function up() {
    if (!dragging) return;
    dragging = false;
    apply();
  }

  /** Some stops up or down, applied once the turning pauses. */
  function nudge(steps: number) {
    if (disabled) return;
    turn(stops[Math.max(0, Math.min(stops.length - 1, index + steps))]);
    clearTimeout(settle);
    settle = setTimeout(apply, 350);
  }

  function wheel(event: WheelEvent) {
    if (disabled) return;
    event.preventDefault();
    nudge(event.deltaY < 0 ? 1 : -1);
  }

  function key(event: KeyboardEvent) {
    const page = Math.max(1, Math.round(stops.length / 8));
    const steps: Record<string, number> = {
      ArrowUp: 1,
      ArrowRight: 1,
      ArrowDown: -1,
      ArrowLeft: -1,
      PageUp: page,
      PageDown: -page,
      Home: -stops.length,
      End: stops.length,
    };
    if (event.key in steps) {
      event.preventDefault();
      nudge(steps[event.key]);
    }
  }
</script>

<div class="cell" {@attach help ? hint(help) : undefined}>
  <div
    class="knob"
    class:dragging
    class:disabled
    role="slider"
    tabindex={disabled ? -1 : 0}
    aria-label={label}
    aria-valuemin={0}
    aria-valuemax={stops.length - 1}
    aria-valuenow={index}
    aria-valuetext={`${format(shown)} ${detail(shown)}`.trim()}
    aria-disabled={disabled}
    onpointerdown={down}
    onpointermove={move}
    onpointerup={up}
    onpointercancel={up}
    onwheel={wheel}
    onkeydown={key}
  >
    <svg viewBox="0 0 120 120" aria-hidden="true">
      <path class="track" d={arc(START, START + SWEEP)} />
      <path class="chosen" d={arc(START, angleOf(index) + 0.01)} />
      {#each ticks as t}
        <line class:lit={t.lit} x1={t.inner.x} y1={t.inner.y} x2={t.outer.x} y2={t.outer.y} />
      {/each}
      {#if marked}
        <circle class="mark" cx={marked.x} cy={marked.y} r="2.5" />
      {/if}
      <circle class="handle" cx={handle.x} cy={handle.y} r="5" />
    </svg>
    <span class="reading">
      <span class="value numeric">{format(shown)}</span>
      <span class="detail">{detail(shown)}</span>
    </span>
  </div>
  <span class="label">{label}</span>
</div>

<style>
  .cell {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.25rem;
    width: 100%;
    min-width: 0;
  }
  .knob {
    position: relative;
    width: min(100%, 7.5rem);
    aspect-ratio: 1;
    border-radius: 50%;
    cursor: grab;
    touch-action: none;
  }
  .knob.dragging {
    cursor: grabbing;
  }
  .knob.disabled {
    cursor: default;
    opacity: 0.5;
  }

  svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    overflow: visible;
  }
  path {
    fill: none;
    stroke-linecap: round;
    stroke-width: 3;
  }
  .track {
    stroke: var(--line);
  }
  .chosen {
    stroke: var(--amber);
  }
  line {
    stroke: var(--dim);
    stroke-width: 1.5;
    stroke-linecap: round;
    opacity: 0.35;
  }
  line.lit {
    stroke: var(--amber);
    opacity: 0.9;
  }
  .mark {
    fill: var(--bone);
  }
  .handle {
    fill: var(--surface);
    stroke: var(--amber);
    stroke-width: 2;
  }
  .knob:not(.disabled):hover .handle,
  .dragging .handle {
    fill: var(--amber);
  }

  .reading {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    pointer-events: none;
  }
  .value {
    font-size: var(--step-1);
    font-weight: 600;
    line-height: 1.1;
  }
  .detail {
    min-height: 1.2em;
    font-size: var(--step--1);
    color: var(--dim);
    line-height: 1.2;
  }
  .label {
    font-size: var(--step--1);
    color: var(--dim);
  }
</style>
