<script lang="ts">
  import { hint } from "./hints.svelte";
  import CompressorIcon from "@lucide/svelte/icons/audio-waveform";
  import CutIcon from "@lucide/svelte/icons/scissors";
  import VolumeIcon from "@lucide/svelte/icons/volume-2";
  import MutedIcon from "@lucide/svelte/icons/volume-x";
  import { clipTracks, clock, mixClip, type Clip, type TrackFile } from "./api";
  import { playTracks } from "./trackPlayback";
  import { library } from "./clipStore.svelte";

  interface Props {
    clip: Clip;
    video: HTMLVideoElement | undefined;
    /** The player's own volume and mute, applied on top of every track. */
    volume: number;
    muted: boolean;
    duration: number;
    time: number;
    /** The part picked on the player's timeline, in seconds, if one is. */
    selection: [number, number] | null;
    /** The lanes are showing. */
    open: boolean;
    /** True once the tracks play through here; the player then silences the video's own sound. */
    active: boolean;
    onnote: (text: string, failed: boolean) => void;
  }
  let { clip, video, volume, muted, duration, time, selection, open, active = $bindable(), onnote }: Props = $props();

  /** The shortest part of a track that can be kept, in seconds. */
  const SHORTEST = 0.2;
  /** The loudest a track can be made: twice as recorded. */
  const LOUDEST = 2;
  /** How far the pointer has to travel, in pixels, before a press counts as a drag. */
  const SLACK = 4;

  interface Line {
    name: string;
    /** 1 is as recorded. */
    level: number;
    muted: boolean;
    /** The part that's heard, in seconds. An end of 0 stands for the end of the clip. */
    start: number;
    end: number;
    /** Stretches inside that part that are silenced, in seconds. */
    gaps: [number, number][];
    /** A microphone has a second version of its track, processed. */
    voiced: boolean;
    processing: boolean;
    /** The outline of its waveform as an SVG path. */
    shape: string;
  }
  let lines = $state<Line[]>([]);
  let failed = $state("");
  let busy = $state(false);

  type Drag =
    | { line: number; what: "start" | "end" | "playhead" | "level" }
    /** Pressed, and not yet moved far enough to tell a turn of the volume from a seek. */
    | { line: number; what: "undecided"; x: number; y: number };
  let dragging = $state<Drag | null>(null);
  /** The level a volume drag started from, and where. */
  let turned = { level: 1, y: 0 };

  const endOf = (line: Line) => (line.end > 0 ? Math.min(line.end, duration || line.end) : duration);
  const silenced = (line: Line, seconds: number) => line.gaps.some(([from, to]) => seconds >= from && seconds < to);
  const gainAt = (line: Line, seconds: number) =>
    !line.muted && seconds >= line.start && seconds <= endOf(line) && !silenced(line, seconds) ? line.level : 0;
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

  /** The files that play: each track's, and after it a microphone's processed version. */
  let files = $state.raw<(TrackFile & { line: number; isVoiced: boolean })[]>([]);

  async function load(path: string) {
    failed = "";
    try {
      const tracks = await clipTracks(path);
      // The clip may have changed while its tracks were being read.
      if (path !== clip.path) return;
      lines = tracks.map((track) => ({
        name: track.name,
        level: 1,
        muted: false,
        start: 0,
        end: 0,
        gaps: [],
        voiced: track.voiced !== null,
        // As the clip's own mix has it.
        processing: track.voiced !== null && clip.processed,
        shape: outline(track.peaks),
      }));
      files = tracks.flatMap((track, line) => [
        { ...track, line, isVoiced: false },
        ...(track.voiced === null ? [] : [{ ...track, path: track.voiced, line, isVoiced: true }]),
      ]);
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
    return () => {
      files = [];
      lines = [];
    };
  });

  $effect(() => {
    if (!video || !files.length) return;
    const stop = playTracks(
      files,
      video,
      (file, seconds) => {
        const line = lines[files[file].line];
        // Of a microphone's two versions, only the one that's switched on is heard.
        return line && files[file].isVoiced === line.processing ? gainAt(line, seconds) : 0;
      },
      () => (muted ? 0 : volume),
    );
    active = true;
    return () => {
      stop();
      active = false;
    };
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
    if (toStart <= reach && toStart <= toEnd) dragging = { line: index, what: "start" };
    else if (toEnd <= reach) dragging = { line: index, what: "end" };
    else dragging = { line: index, what: "undecided", x: event.clientX, y: event.clientY };
    lane.setPointerCapture(event.pointerId);
    move(event);
  }

  function move(event: PointerEvent) {
    if (!dragging) return;
    const line = lines[dragging.line];
    if (dragging.what === "undecided") {
      const [across, along] = [Math.abs(event.clientX - dragging.x), Math.abs(event.clientY - dragging.y)];
      if (Math.max(across, along) < SLACK) return;
      // Up and down turns the track's volume, the way it does in an editor; sideways seeks.
      turned = { level: line.level, y: event.clientY };
      dragging = { line: dragging.line, what: along > across ? "level" : "playhead" };
    }
    const seconds = at(event, event.currentTarget as HTMLElement);
    if (dragging.what === "start") line.start = Math.max(0, Math.min(seconds, endOf(line) - SHORTEST));
    else if (dragging.what === "end") line.end = Math.min(duration, Math.max(seconds, line.start + SHORTEST));
    else if (dragging.what === "level") {
      // A pixel is a percent, so the whole range is within easy reach of a short lane.
      const level = turned.level + (turned.y - event.clientY) / 100;
      line.level = Math.round(Math.min(LOUDEST, Math.max(0, level)) * 100) / 100;
    } else if (video) video.currentTime = seconds;
  }

  function up(event: PointerEvent) {
    // A press that never became a drag is a click: go there.
    if (dragging?.what === "undecided" && video) video.currentTime = at(event, event.currentTarget as HTMLElement);
    dragging = null;
  }

  /** Silences the part picked on the timeline in one track. */
  function cut(line: Line) {
    if (!selection) return;
    line.gaps.push([selection[0], selection[1]]);
  }

  const edits = $derived(
    lines.map((line) => ({
      gain: line.muted ? 0 : line.level,
      start: line.start,
      end: endOf(line),
      gaps: line.gaps,
      voice: line.processing,
    })),
  );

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
              class="tool"
              aria-label={line.muted ? `Unmute ${line.name}` : `Mute ${line.name}`}
              aria-pressed={line.muted}
              onclick={() => (line.muted = !line.muted)}
            >
              {#if line.muted || line.level === 0}<MutedIcon size={15} />{:else}<VolumeIcon size={15} />{/if}
            </button>
            <span class="name" {@attach hint(line.name)}>{line.name}</span>
            <span class="part numeric">{clock(line.start)} to {clock(endOf(line))}</span>
            {#if line.voiced}
              <button
                class="tool switch"
                aria-label="Voice processing"
                {@attach hint("Voice processing")}
                aria-pressed={line.processing}
                onclick={() => (line.processing = !line.processing)}
              >
                <CompressorIcon size={15} />
              </button>
            {/if}
            <button
              class="tool"
              aria-label="Silence the selection in {line.name}"
              {@attach hint("Silence the selection")}
              disabled={!selection}
              onclick={() => cut(line)}
            >
              <CutIcon size={15} />
            </button>
            <output class="numeric">{Math.round(line.level * 100)}%</output>
          </div>
          <div
            class="wave"
            class:turning={dragging?.line === i && dragging.what === "level"}
            role="slider"
            tabindex="-1"
            aria-label="{line.name} volume"
            aria-valuemin={0}
            aria-valuemax={LOUDEST * 100}
            aria-valuenow={Math.round(line.level * 100)}
            aria-valuetext="{Math.round(line.level * 100)}%"
            onpointerdown={(event) => down(event, i)}
            onpointermove={move}
            onpointerup={up}
            onpointercancel={() => (dragging = null)}
          >
            <!-- Drawn as loud as it will be heard, up to what fits the lane. -->
            <svg
              viewBox="0 0 600 100"
              preserveAspectRatio="none"
              aria-hidden="true"
              style:transform="scaleY({Math.min(line.level, 1.4)})"
            >
              <path d={line.shape} />
            </svg>
            <div class="kept" style:left={percent(line.start)} style:width={percent(endOf(line) - line.start)}>
              <span class="handle"></span>
              <span class="level" style:top="{(1 - line.level / LOUDEST) * 100}%"></span>
              <span class="handle"></span>
            </div>
            {#each line.gaps as [from, to], gap}
              <button
                class="gap"
                style:left={percent(from)}
                style:width={percent(to - from)}
                aria-label="Bring back {clock(from)} to {clock(to)} of {line.name}"
                {@attach hint("Bring back")}
                onpointerdown={(event) => event.stopPropagation()}
                onclick={() => line.gaps.splice(gap, 1)}
              ></button>
            {/each}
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
    /* Three tracks, the usual number, fit without scrolling where the window is tall enough. */
    max-height: min(19.5rem, 42vh);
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
    gap: 0.35rem;
    min-width: 0;
  }
  .tool {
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
  .tool:hover:not(:disabled) {
    background: var(--raised);
    color: var(--bone);
  }
  .tool:disabled {
    opacity: 0.35;
    cursor: default;
  }
  .tool[aria-pressed="true"] {
    color: var(--coral);
  }
  .tool.switch[aria-pressed="true"] {
    color: var(--amber);
  }
  .name {
    flex: 0 1 auto;
    min-width: 2rem;
    margin-left: 0.15rem;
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
  output {
    flex: none;
    width: 2.8rem;
    font-size: var(--step--1);
    color: var(--dim);
    text-align: right;
  }

  .wave {
    position: relative;
    height: 2.75rem;
    border: 1px solid var(--line);
    border-radius: 5px;
    background: var(--ink);
    cursor: ns-resize;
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
    position: relative;
    width: 6px;
    margin: -1px;
    border-radius: 3px;
    background: var(--amber);
    cursor: ew-resize;
  }
  .silent .handle {
    background: var(--dim);
  }
  /* Where the volume sits: the top of the lane is the loudest, the bottom silent. */
  .level {
    position: absolute;
    left: 0;
    right: 0;
    height: 2px;
    margin-top: -1px;
    background: var(--amber);
    pointer-events: none;
  }
  .silent .level {
    background: var(--dim);
  }
  .turning .level {
    background: var(--bone);
  }
  .gap {
    position: absolute;
    top: 0;
    bottom: 0;
    min-width: 3px;
    padding: 0;
    border: 0;
    border-inline: 1px solid var(--line);
    background: repeating-linear-gradient(
      -45deg,
      color-mix(in srgb, var(--ink) 88%, transparent) 0 5px,
      color-mix(in srgb, var(--raised) 88%, transparent) 5px 10px
    );
    cursor: pointer;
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
