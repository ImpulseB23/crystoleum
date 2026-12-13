<script lang="ts">
  import { hint } from "./hints.svelte";
  import { clock, fileSize, replayLengths, span } from "./api";

  interface Props {
    seconds: number;
    /** How much is held right now; grows to `seconds` after capture starts. */
    buffered: number;
    /** Size of what's held, in bytes. */
    bytes: number;
    capturing: boolean;
    /** Program whose window capture is waiting for, if any. */
    waiting: string | null;
    /** The disk limit is holding the replay below its set length. */
    limited: boolean;
    busy: boolean;
    /** Goes up by one each time a clip is saved; the ring pulses in answer. */
    saves: number;
    /** A recording is running, so instant replay can't be switched. */
    locked: boolean;
    onsave: () => void;
    /** Called when the middle has been held long enough to switch instant replay. */
    ontoggle: () => void;
    /** Called when the knob settles on a new replay length. */
    onlength: (seconds: number) => Promise<void>;
  }
  let { seconds, buffered, bytes, capturing, waiting, limited, busy, saves, locked, onsave, ontoggle, onlength }: Props =
    $props();

  // The knob sweeps three quarters of a circle, open at the bottom, like a volume dial.
  const CENTER = 160;
  const RADIUS = 146;
  const START = 135;
  const SWEEP = 270;
  const stops = replayLengths;
  // Longer ticks, to find your place among the others.
  const major = [15, 60, 300, 600, 1200];

  /** Length under the pointer while turning, before it's applied. */
  let preview = $state<number | null>(null);
  let dragging = $state(false);
  let settle: ReturnType<typeof setTimeout> | undefined;

  const selected = $derived(preview ?? seconds);
  const index = $derived(nearest(selected));
  const held = $derived(Math.min(buffered, seconds));

  function nearest(length: number): number {
    let best = 0;
    for (let i = 1; i < stops.length; i++) {
      if (Math.abs(stops[i] - length) < Math.abs(stops[best] - length)) best = i;
    }
    return best;
  }

  const angleOf = (i: number) => START + (SWEEP * i) / (stops.length - 1);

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
  const ticks = $derived(
    stops.map((length, i) => ({
      outer: point(angleOf(i), RADIUS - 8),
      inner: point(angleOf(i), RADIUS - (major.includes(length) ? 18 : 13)),
      lit: i <= index,
    })),
  );
  // The bright arc is what's buffered, as a share of the selected length.
  const filled = $derived(START + (angleOf(index) - START) * (preview === null ? held / seconds : 0));

  function indexAt(event: PointerEvent, element: Element): number {
    const box = element.getBoundingClientRect();
    const dx = event.clientX - (box.left + box.width / 2);
    const dy = event.clientY - (box.top + box.height / 2);
    let turn = ((Math.atan2(dy, dx) * 180) / Math.PI - START + 360) % 360;
    // In the gap at the bottom, stick to whichever end is closer.
    if (turn > SWEEP) turn = turn < SWEEP + (360 - SWEEP) / 2 ? SWEEP : 0;
    return Math.round((turn / SWEEP) * (stops.length - 1));
  }

  async function apply() {
    clearTimeout(settle);
    const next = preview;
    if (next !== null && next !== seconds) await onlength(next);
    preview = null;
  }

  function down(event: PointerEvent) {
    // The save button in the middle keeps its own clicks.
    if (!capturing || (event.target as Element).closest("button")) return;
    const dial = event.currentTarget as HTMLElement;
    dial.setPointerCapture(event.pointerId);
    dragging = true;
    preview = stops[indexAt(event, dial)];
  }

  function move(event: PointerEvent) {
    if (dragging) preview = stops[indexAt(event, event.currentTarget as HTMLElement)];
  }

  function up() {
    if (!dragging) return;
    dragging = false;
    apply();
  }

  /** One stop up or down, applied once the turning pauses. */
  function nudge(steps: number) {
    if (!capturing) return;
    preview = stops[Math.max(0, Math.min(stops.length - 1, index + steps))];
    clearTimeout(settle);
    settle = setTimeout(apply, 350);
  }

  function wheel(event: WheelEvent) {
    event.preventDefault();
    nudge(event.deltaY < 0 ? 1 : -1);
  }

  function key(event: KeyboardEvent) {
    const steps: Record<string, number> = {
      ArrowUp: 1,
      ArrowRight: 1,
      ArrowDown: -1,
      ArrowLeft: -1,
      Home: -stops.length,
      End: stops.length,
    };
    if (event.key in steps && event.target === event.currentTarget) {
      event.preventDefault();
      nudge(steps[event.key]);
    }
  }

  // Holding the middle switches instant replay on or off; a short press saves. Nothing shows
  // for as long as the press could still be a tap. After that the button swells and a ring
  // closes around it, so the switch never comes as a surprise.
  const HOLD = 600;
  const TAP = 250;
  /** How far the hold has come, 0 to 1. */
  let hold = $state(0);
  let holding = $state(false);
  let switched = $state(0);
  let pressed = 0;
  let frame = 0;

  function press() {
    if (holding || busy || locked || preview !== null) return;
    holding = true;
    pressed = performance.now();
    const step = (now: number) => {
      if (!holding) return;
      hold = Math.min(1, Math.max(0, now - pressed - TAP) / HOLD);
      if (hold < 1) {
        frame = requestAnimationFrame(step);
        return;
      }
      holding = false;
      hold = 0;
      switched += 1;
      ontoggle();
    };
    frame = requestAnimationFrame(step);
  }

  function release(save: boolean) {
    if (!holding) return;
    holding = false;
    cancelAnimationFrame(frame);
    hold = 0;
    if (save && capturing && performance.now() - pressed < TAP) onsave();
  }

  function pressKey(event: KeyboardEvent) {
    if (event.key !== " " && event.key !== "Enter") return;
    // The button's own click would save on every press, held or not.
    event.preventDefault();
    if (!event.repeat) press();
  }

  function releaseKey(event: KeyboardEvent) {
    if (event.key === " " || event.key === "Enter") release(true);
  }

  /** Clicks that come without a press, as assistive technology sends them. */
  function click(event: MouseEvent) {
    if (event.detail === 0 && capturing && !busy && preview === null) onsave();
  }
</script>

<div
  class="loop"
  class:off={!capturing}
  class:dragging
  role="slider"
  tabindex={capturing ? 0 : -1}
  aria-label="Replay length"
  aria-valuemin={0}
  aria-valuemax={stops.length - 1}
  aria-valuenow={index}
  aria-valuetext={span(selected)}
  aria-disabled={!capturing}
  onpointerdown={down}
  onpointermove={move}
  onpointerup={up}
  onpointercancel={up}
  onwheel={wheel}
  onkeydown={key}
>
  <svg viewBox="0 0 320 320" aria-hidden="true">
    {#key saves + switched}
      {#if saves + switched > 0}
        <circle class="saved" cx={CENTER} cy={CENTER} r={RADIUS} />
      {/if}
    {/key}
    <path class="track" d={arc(START, START + SWEEP)} />
    <path class="chosen" d={arc(START, angleOf(index) + 0.01)} />
    {#if filled > START + 0.5}
      <path class="filled" d={arc(START, filled)} />
    {/if}
    {#each ticks as t}
      <line class:lit={t.lit} x1={t.inner.x} y1={t.inner.y} x2={t.outer.x} y2={t.outer.y} />
    {/each}
    <circle class="handle" cx={handle.x} cy={handle.y} r="9" />
    {#if hold > 0}
      <circle
        class="hold"
        cx={CENTER}
        cy={CENTER}
        r={114 + hold * 7}
        pathLength="1"
        stroke-dasharray="1"
        stroke-dashoffset={1 - hold}
      />
    {/if}
    <text class="end" x={point(START).x - 4} y="300" text-anchor="middle">15s</text>
    <text class="end" x={point(START + SWEEP).x + 4} y="300" text-anchor="middle">20m</text>
    <text class="end" x="160" y="300" text-anchor="middle">Replay length</text>
  </svg>

  <button
    class="save"
    class:holding={hold > 0}
    style:--hold={hold}
    disabled={busy}
    {@attach hint(locked ? undefined : capturing || waiting ? "Hold to turn off" : "Hold to turn on")}
    onpointerdown={(e) => {
      if (e.button !== 0) return;
      e.currentTarget.setPointerCapture(e.pointerId);
      press();
    }}
    onpointerup={() => release(true)}
    onpointercancel={() => release(false)}
    onkeydown={pressKey}
    onkeyup={releaseKey}
    onblur={() => release(false)}
    onclick={click}
  >
    {#if waiting}
      <span class="verb">Waiting for</span>
      <span class="program">{waiting}</span>
    {:else if !capturing}
      <span class="verb">Replay off</span>
      {#if !locked}<span class="of">Hold to turn on</span>{/if}
    {:else if preview !== null}
      <span class="verb">Replay length</span>
      <span class="length numeric">{clock(preview)}</span>
    {:else}
      <span class="verb">Save replay</span>
      <span class="length numeric">{clock(held)}</span>
      <span class="of numeric">{fileSize(bytes)}{limited ? ", disk limit" : ""}</span>
    {/if}
  </button>
</div>

<style>
  .loop {
    position: relative;
    width: min(100%, var(--dial, 220px));
    /* The text inside is sized against the dial, so it keeps fitting when the dial shrinks. */
    container-type: inline-size;
    aspect-ratio: 1;
    margin: 0 auto;
    border-radius: 50%;
    cursor: grab;
    touch-action: none;
  }
  .loop.dragging {
    cursor: grabbing;
  }
  .loop.off {
    cursor: default;
  }

  svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }

  path {
    fill: none;
    stroke-linecap: round;
  }
  .track {
    stroke: var(--line);
    stroke-width: 4;
  }
  .chosen {
    stroke: var(--amber);
    stroke-width: 4;
    opacity: 0.3;
  }
  .filled {
    stroke: var(--amber);
    stroke-width: 4;
  }

  .saved {
    fill: none;
    stroke: var(--amber);
    stroke-width: 3;
    transform-box: fill-box;
    transform-origin: center;
    animation: saved 700ms ease-out forwards;
  }
  @keyframes saved {
    from {
      opacity: 0.9;
    }
    to {
      opacity: 0;
      scale: 1.09;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .saved {
      display: none;
    }
  }

  line {
    stroke: var(--dim);
    stroke-width: 2;
    stroke-linecap: round;
    opacity: 0.35;
  }
  line.lit {
    stroke: var(--amber);
    opacity: 0.9;
  }

  .handle {
    fill: var(--surface);
    stroke: var(--amber);
    stroke-width: 3;
  }
  .loop:hover .handle,
  .dragging .handle {
    fill: var(--amber);
  }

  .end {
    fill: var(--dim);
    font-size: 11px;
  }

  .off .chosen,
  .off .filled,
  .off .handle {
    display: none;
  }
  .off line.lit {
    stroke: var(--dim);
    opacity: 0.35;
  }

  .save {
    position: absolute;
    inset: 16%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 2px;
    border: 1px solid var(--line);
    border-radius: 50%;
    background: var(--ink);
    scale: calc(1 + var(--hold, 0) * 0.07);
    box-shadow: 0 0 calc(var(--hold, 0) * 44px) color-mix(in srgb, var(--amber) calc(var(--hold, 0) * 55%), transparent);
    transition:
      background 120ms,
      scale 220ms cubic-bezier(0.3, 1.5, 0.5, 1),
      box-shadow 220ms;
  }
  /* While held, the size follows the hold itself, frame by frame. */
  .save.holding {
    transition: background 120ms;
  }
  .save:hover:not(:disabled) {
    background: var(--raised);
  }

  .hold {
    fill: none;
    stroke: var(--amber);
    stroke-width: 4;
    stroke-linecap: round;
    transform-box: fill-box;
    transform-origin: center;
    rotate: -90deg;
  }
  @media (prefers-reduced-motion: reduce) {
    .save {
      scale: 1;
    }
  }
  .save:disabled {
    cursor: inherit;
  }
  .off .save {
    color: var(--dim);
  }

  .verb {
    font-size: min(var(--step-0), 7.3cqw);
    color: var(--dim);
  }
  .length {
    font-size: min(3.5rem, 25.5cqw);
    font-weight: 650;
    font-variation-settings: "wdth" 82;
    line-height: 1;
    letter-spacing: -0.02em;
  }
  .program {
    max-width: 80%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--step-1);
    font-weight: 600;
  }
  .of {
    margin-top: 0.3rem;
    font-size: min(var(--step--1), 6.2cqw);
    color: var(--dim);
  }
</style>
