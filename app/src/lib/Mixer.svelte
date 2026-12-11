<script lang="ts">
  import VolumeIcon from "@lucide/svelte/icons/volume-2";
  import MutedIcon from "@lucide/svelte/icons/volume-x";
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { clipTracks, clock, mixClip, type Clip } from "./api";
  import { library } from "./clipStore.svelte";

  interface Props {
    clip: Clip;
    video: HTMLVideoElement | undefined;
    /** The player's own volume and mute, applied on top of every track. */
    volume: number;
    muted: boolean;
    duration: number;
    time: number;
    /** The lanes are showing. */
    open: boolean;
    /** True once the tracks play through here; the player then silences the video's own sound. */
    active: boolean;
    onnote: (text: string, failed: boolean) => void;
  }
  let { clip, video, volume, muted, duration, time, open, active = $bindable(), onnote }: Props = $props();

  /** The shortest part of a track that can be kept, in seconds. */
  const SHORTEST = 0.2;

  interface Line {
    name: string;
    /** 1 is as recorded. */
    level: number;
    muted: boolean;
    /** The part that's heard, in seconds. An end of 0 stands for the end of the clip. */
    start: number;
    end: number;
    /** The outline of its waveform as an SVG path. */
    shape: string;
  }
  let lines = $state<Line[]>([]);
  let failed = $state("");
  let busy = $state(false);
  let dragging = $state<{ line: number; edge: "start" | "end" | "playhead" } | null>(null);

  const endOf = (line: Line) => (line.end > 0 ? Math.min(line.end, duration || line.end) : duration);
  const gainAt = (line: Line, seconds: number) =>
    !line.muted && seconds >= line.start && seconds <= endOf(line) ? line.level : 0;
  const percent = (seconds: number) => `${duration ? (seconds / duration) * 100 : 0}%`;

  /** A filled outline, mirrored around the middle, from a track's loudest moments. */
  function outline(peaks: number[]): string {
    if (!peaks.length) return "";
    // Quiet sound would be a flat line at true scale; the square root keeps it readable.
    const height = (peak: number) => Math.sqrt(peak) * 46;
    const top = peaks.map((peak, i) => `${i} ${50 - height(peak)}`);
    const bottom = peaks.map((peak, i) => `${i} ${50 + height(peak)}`).reverse();
    return `M ${top.join(" L ")} L ${bottom.join(" L ")} Z`;
  }

  // What plays each track. A video element only ever plays its first sound track, so each one
  // is loaded as its own file and kept in step with the picture.
  let players: { element: HTMLAudioElement; gain: GainNode }[] = [];
  let context: AudioContext | undefined;
  let master: GainNode | undefined;

  function close() {
    for (const { element } of players) {
      element.pause();
      element.removeAttribute("src");
      element.load();
    }
    players = [];
    void context?.close();
    context = master = undefined;
    lines = [];
    active = false;
  }

  async function load(path: string) {
    failed = "";
    try {
      const tracks = await clipTracks(path);
      // The clip may have changed while its tracks were being read.
      if (path !== clip.path) return;
      context = new AudioContext();
      master = context.createGain();
      master.connect(context.destination);
      players = tracks.map((track) => {
        const element = new Audio();
        element.crossOrigin = "anonymous";
        element.preload = "auto";
        element.src = convertFileSrc(track.path);
        const gain = context!.createGain();
        context!.createMediaElementSource(element).connect(gain).connect(master!);
        return { element, gain };
      });
      lines = tracks.map((track) => ({
        name: track.name,
        level: 1,
        muted: false,
        start: 0,
        end: 0,
        shape: outline(track.peaks),
      }));
      active = true;
      follow();
    } catch (error) {
      failed = String(error);
    }
  }

  // A clip with separate tracks and no mix of them always plays through here, so nothing is
  // missing from what you hear. Any other clip does once the lanes are opened.
  const wanted = $derived(open || (clip.tracks.length > 1 && !clip.mixed));
  $effect(() => {
    const path = clip.path;
    if (!wanted) return;
    void load(path);
    return close;
  });

  /** Puts every track where the picture is and in the same state: playing or paused. */
  function follow() {
    if (!video) return;
    for (const { element } of players) {
      if (Math.abs(element.currentTime - video.currentTime) > 0.07) element.currentTime = video.currentTime;
      element.playbackRate = video.playbackRate;
      if (video.paused && !element.paused) element.pause();
      if (!video.paused && element.paused) {
        void context?.resume();
        void element.play().catch(() => {});
      }
    }
  }
  $effect(() => {
    if (!video || !active) return;
    const target = video;
    const events = ["play", "pause", "seeking", "seeked", "ratechange", "timeupdate"];
    for (const name of events) target.addEventListener(name, follow);
    return () => {
      for (const name of events) target.removeEventListener(name, follow);
    };
  });

  // Levels follow the picture frame by frame, so a track goes quiet exactly where its part ends.
  $effect(() => {
    if (!video || !active) return;
    const target = video;
    let frame = 0;
    const apply = () => {
      lines.forEach((line, i) => {
        if (players[i]) players[i].gain.gain.value = gainAt(line, target.currentTime);
      });
      if (master) master.gain.value = muted ? 0 : volume;
      frame = requestAnimationFrame(apply);
    };
    apply();
    return () => cancelAnimationFrame(frame);
  });

  function at(event: PointerEvent, lane: HTMLElement): number {
    const box = lane.getBoundingClientRect();
    return Math.min(1, Math.max(0, (event.clientX - box.left) / box.width)) * duration;
  }

  function down(event: PointerEvent, index: number) {
    if (!duration) return;
    const lane = event.currentTarget as HTMLElement;
    const line = lines[index];
    const seconds = at(event, lane);
    // A handle is grabbed from a few pixels either side of it.
    const reach = (10 / lane.getBoundingClientRect().width) * duration;
    const toStart = Math.abs(seconds - line.start);
    const toEnd = Math.abs(seconds - endOf(line));
    const edge = toStart <= reach && toStart <= toEnd ? "start" : toEnd <= reach ? "end" : "playhead";
    dragging = { line: index, edge };
    lane.setPointerCapture(event.pointerId);
    move(event);
  }

  function move(event: PointerEvent) {
    if (!dragging) return;
    const line = lines[dragging.line];
    const seconds = at(event, event.currentTarget as HTMLElement);
    if (dragging.edge === "start") line.start = Math.max(0, Math.min(seconds, endOf(line) - SHORTEST));
    else if (dragging.edge === "end") line.end = Math.min(duration, Math.max(seconds, line.start + SHORTEST));
    else if (video) video.currentTime = seconds;
  }

  const edits = $derived(lines.map((line) => ({ gain: line.muted ? 0 : line.level, start: line.start, end: endOf(line) })));

  async function save() {
    busy = true;
    try {
      await mixClip(clip.path, edits);
      library.version++;
      onnote("Saved the mix as a new clip", false);
    } catch (error) {
      onnote(String(error), true);
    } finally {
      busy = false;
    }
  }
</script>

{#if open}
  <div class="lanes" role="group" aria-label="Audio tracks">
    {#if failed}
      <p class="failed">{failed}</p>
    {:else if !lines.length}
      <p>Reading tracks</p>
    {:else}
      {#each lines as line, i}
        <div class="lane" class:silent={line.muted}>
          <div class="head">
            <button
              class="mute"
              aria-label={line.muted ? `Unmute ${line.name}` : `Mute ${line.name}`}
              aria-pressed={line.muted}
              onclick={() => (line.muted = !line.muted)}
            >
              {#if line.muted || line.level === 0}<MutedIcon size={15} />{:else}<VolumeIcon size={15} />{/if}
            </button>
            <span class="name" title={line.name}>{line.name}</span>
            <span class="part numeric">{clock(line.start)} to {clock(endOf(line))}</span>
            <input
              type="range"
              min="0"
              max="2"
              step="0.05"
              aria-label="{line.name} volume"
              disabled={line.muted}
              bind:value={line.level}
            />
            <output class="numeric">{Math.round(line.level * 100)}%</output>
          </div>
          <div
            class="wave"
            class:dragging={dragging?.line === i}
            role="group"
            aria-label="{line.name}, {clock(line.start)} to {clock(endOf(line))}"
            onpointerdown={(event) => down(event, i)}
            onpointermove={move}
            onpointerup={() => (dragging = null)}
            onpointercancel={() => (dragging = null)}
          >
            <svg viewBox="0 0 600 100" preserveAspectRatio="none" aria-hidden="true">
              <path d={line.shape} />
            </svg>
            <div class="kept" style:left={percent(line.start)} style:width={percent(endOf(line) - line.start)}>
              <span class="handle"></span>
              <span class="handle"></span>
            </div>
            <div class="playhead" style:left={percent(time)}></div>
          </div>
        </div>
      {/each}
      <div class="foot">
        <button class="save" disabled={busy || edits.every((edit) => edit.gain === 0)} onclick={save}>Save copy</button>
      </div>
    {/if}
  </div>
{/if}

<style>
  .lanes {
    flex: none;
    display: grid;
    gap: 0.5rem;
    max-height: 14rem;
    overflow-y: auto;
    padding: 0.6rem 0.75rem;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--surface);
  }
  p {
    font-size: var(--step--1);
    color: var(--dim);
  }
  .failed {
    color: var(--coral);
  }

  .lane {
    display: grid;
    gap: 0.2rem;
    min-width: 0;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    min-width: 0;
  }
  .mute {
    display: grid;
    place-items: center;
    flex: none;
    width: 1.6rem;
    height: 1.6rem;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--dim);
  }
  .mute:hover {
    background: var(--raised);
    color: var(--bone);
  }
  .mute[aria-pressed="true"] {
    color: var(--coral);
  }
  .name {
    flex: 0 1 auto;
    min-width: 2rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--step--1);
  }
  .part {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--step--1);
    color: var(--dim);
  }
  input {
    flex: 0 1 7rem;
    min-width: 3rem;
    accent-color: var(--amber);
  }
  output {
    flex: none;
    width: 2.8rem;
    font-size: var(--step--1);
    color: var(--dim);
    text-align: right;
  }

  .wave {
    position: relative;
    height: 2rem;
    border: 1px solid var(--line);
    border-radius: 5px;
    background: var(--ink);
    cursor: pointer;
    touch-action: none;
    overflow: hidden;
  }
  svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }
  path {
    fill: var(--dim);
    opacity: 0.55;
  }
  .kept {
    position: absolute;
    top: 0;
    bottom: 0;
    display: flex;
    justify-content: space-between;
    background: color-mix(in srgb, var(--amber) 20%, transparent);
    border: 1px solid var(--amber);
    border-radius: 4px;
  }
  .silent .kept {
    border-color: var(--line);
    background: transparent;
  }
  .handle {
    width: 6px;
    margin: -1px;
    border-radius: 3px;
    background: var(--amber);
    cursor: ew-resize;
  }
  .silent .handle {
    background: var(--dim);
  }
  .playhead {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 2px;
    margin-left: -1px;
    background: var(--bone);
    pointer-events: none;
  }

  /* Stays in reach however many tracks there are to scroll through. */
  .foot {
    position: sticky;
    bottom: -0.6rem;
    display: flex;
    justify-content: flex-end;
    margin: 0 -0.75rem -0.6rem;
    padding: 0.5rem 0.75rem;
    background: var(--surface);
  }
  .save {
    padding: 0.35rem 0.8rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: transparent;
    white-space: nowrap;
  }
  .save:hover:not(:disabled) {
    border-color: var(--dim);
  }
  .save:disabled {
    opacity: 0.4;
    cursor: default;
  }
</style>
