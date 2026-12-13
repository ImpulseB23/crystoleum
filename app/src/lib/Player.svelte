<script lang="ts">
  import { hint } from "./hints.svelte";
  import BackIcon from "@lucide/svelte/icons/arrow-left";
  import PreviousIcon from "@lucide/svelte/icons/chevron-left";
  import NextIcon from "@lucide/svelte/icons/chevron-right";
  import FullIcon from "@lucide/svelte/icons/maximize";
  import WindowedIcon from "@lucide/svelte/icons/minimize";
  import CopyIcon from "@lucide/svelte/icons/copy";
  import FolderIcon from "@lucide/svelte/icons/folder-open";
  import PauseIcon from "@lucide/svelte/icons/pause";
  import PlayIcon from "@lucide/svelte/icons/play";
  import SaveIcon from "@lucide/svelte/icons/save";
  import RemoveIcon from "@lucide/svelte/icons/eraser";
  import CutIcon from "@lucide/svelte/icons/scissors";
  import FrameBackIcon from "@lucide/svelte/icons/step-back";
  import FrameForwardIcon from "@lucide/svelte/icons/step-forward";
  import ShareIcon from "@lucide/svelte/icons/share-2";
  import DeleteIcon from "@lucide/svelte/icons/trash";
  import RestoreIcon from "@lucide/svelte/icons/undo-2";
  import VolumeIcon from "@lucide/svelte/icons/volume-2";
  import MutedIcon from "@lucide/svelte/icons/volume-x";
  import MixerIcon from "@lucide/svelte/icons/sliders-horizontal";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import {
    clipUrl,
    clock,
    copyClip,
    deleteClip,
    fileSize,
    onShareProgress,
    revealClip,
    editClip,
    type Clip,
  } from "./api";
  import { smooth } from "./smooth";
  import Mixer from "./Mixer.svelte";
  import { kindOf, library, openShare, player } from "./clipStore.svelte";
  import { menu, openMenu, type MenuEntry } from "./menu.svelte";

  interface Props {
    clip: Clip;
    /** The clips either side of this one in the list, for stepping through them. */
    previous?: Clip;
    next?: Clip;
  }
  let { clip, previous, next }: Props = $props();

  const appWindow = getCurrentWindow();
  /** The player covers the whole screen. */
  let full = $state(false);

  async function setFull(value: boolean) {
    await appWindow.setFullscreen(value);
    full = value;
  }
  // In full screen the controls get out of the way while the clip plays and nothing moves.
  let idle = $state(false);
  let resting: ReturnType<typeof setTimeout> | undefined;
  function wake() {
    idle = false;
    clearTimeout(resting);
    resting = setTimeout(() => (idle = true), 2500);
  }
  $effect(() => () => clearTimeout(resting));
  // The countdown also starts by itself when full screen or playback does.
  $effect(() => {
    if (full && !paused) wake();
  });

  // Leaving the player leaves full screen with it.
  $effect(() => () => void appWindow.setFullscreen(false));

  /** The shortest part that can be kept, in seconds. */
  const SHORTEST = 0.5;

  let video = $state<HTMLVideoElement>();
  let picture = $state<HTMLCanvasElement>();
  $effect(() => {
    if (video && picture) return smooth(picture, video, "contain");
  });
  let track = $state<HTMLElement>();
  let duration = $state(0);
  let time = $state(0);
  let paused = $state(true);
  const lastVolume = Number(localStorage.getItem("volume") ?? 1);
  let volume = $state(lastVolume >= 0 && lastVolume <= 1 ? lastVolume : 1);
  let muted = $state(false);
  /** The level shows over the picture for a moment after the wheel changes it. */
  let levelShown = $state(false);
  let levelTimer: ReturnType<typeof setTimeout> | undefined;
  let mixerOpen = $state(false);
  /** The sound tracks are playing through the mixer, so the video's own sound stays off. */
  let mixing = $state(false);
  $effect(() => {
    if (video) video.volume = volume;
  });
  $effect(() => localStorage.setItem("volume", String(volume)));
  $effect(() => () => clearTimeout(levelTimer));

  function turn(event: WheelEvent) {
    event.preventDefault();
    const next = volume + (event.deltaY < 0 ? 0.05 : -0.05);
    volume = Math.min(1, Math.max(0, Math.round(next * 100) / 100));
    muted = false;
    levelShown = true;
    clearTimeout(levelTimer);
    levelTimer = setTimeout(() => (levelShown = false), 900);
  }
  // The part to keep. It's the whole clip until a handle is moved.
  let start = $state(0);
  let end = $state(0);
  /** Parts taken out, in seconds. They're skipped when playing and left out when saving. */
  let cuts = $state<[number, number][]>([]);
  /** Where the clip has been split, in seconds. A split only divides: nothing is taken out by it. */
  let splits = $state<number[]>([]);
  /** Earlier states of the edit, newest last, for undoing. */
  let past: string[] = [];
  let dragging = $state<"start" | "end" | "playhead" | null>(null);
  /** How far a trim being saved has got, as a fraction. */
  let saving = $state<number | null>(null);
  let note = $state<{ text: string; failed: boolean } | null>(null);

  const date = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
  const still = $derived(clip.kind === "screenshot");
  const trimmed = $derived(duration > 0 && (start > 0.05 || end < duration - 0.05));
  /** What a save keeps: the selection, or the whole clip, without the parts taken out. */
  const keep = $derived.by(() => {
    const left: [number, number][] = [];
    let from = trimmed ? start : 0;
    const to = trimmed ? end : duration;
    for (const [cutStart, cutEnd] of [...cuts].sort((a, b) => a[0] - b[0])) {
      if (cutStart > from) left.push([from, Math.min(cutStart, to)]);
      from = Math.max(from, cutEnd);
    }
    left.push([from, to]);
    return left.filter(([a, b]) => b - a > 0.05);
  });
  const kept = $derived(keep.reduce((total, [a, b]) => total + b - a, 0));
  /** Every place the kept stretch is divided: its ends, the splits and the edges of what's out. */
  const edges = $derived(
    [...new Set([start, end, ...splits, ...cuts.flat()])].filter((at) => at >= start && at <= end).sort((a, b) => a - b),
  );
  /** The part the playhead is in, unless that part has been taken out. */
  const part = $derived.by((): [number, number] | null => {
    if (!duration || cuts.some(([from, to]) => time >= from && time < to)) return null;
    let from = start;
    let to = end;
    for (const edge of edges) {
      if (edge <= time) from = edge;
      else {
        to = edge;
        break;
      }
    }
    return [from, to];
  });
  const canSplit = $derived(saving === null && edges.every((edge) => Math.abs(edge - time) > SHORTEST) && part !== null);
  // Removing the only part there is would leave nothing to save.
  const canRemove = $derived(saving === null && part !== null && kept - (part[1] - part[0]) > SHORTEST);
  const canSave = $derived((trimmed || cuts.length > 0) && keep.length > 0 && saving === null);
  const canShare = $derived(saving === null && duration > 0);
  const percent = (seconds: number) => `${duration ? (seconds / duration) * 100 : 0}%`;

  // A different clip starts from scratch.
  $effect(() => {
    void clip.path;
    start = 0;
    end = 0;
    cuts = [];
    splits = [];
    past = [];
    note = null;
    zoom = 1;
    offset = { x: 0, y: 0 };
  });

  $effect(() => {
    const stop = onShareProgress((fraction) => {
      if (saving !== null) saving = fraction;
    });
    return () => void stop.then((unlisten) => unlisten());
  });

  function loaded() {
    end = duration;
  }

  // Playback stays inside the part being kept, and jumps over what's been taken out.
  function tick() {
    if (paused) return;
    const cut = cuts.find(([from, to]) => time >= from && time < to);
    if (cut) time = cut[1];
    if (time >= end) {
      paused = true;
      time = end;
    }
  }

  function toggle() {
    if (paused && (time >= end - 0.05 || time < start)) time = start;
    paused = !paused;
  }

  /** One frame at 60 fps, the finest step any recording has. */
  const FRAME = 1 / 60;

  function step(frames: number) {
    paused = true;
    seek(time + frames * FRAME);
  }

  // A screenshot can be magnified with the wheel and moved around by dragging.
  let zoom = $state(1);
  let offset = $state({ x: 0, y: 0 });
  let panning = $state<{ x: number; y: number } | null>(null);

  function magnify(event: WheelEvent) {
    event.preventDefault();
    const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
    const next = Math.min(8, Math.max(1, zoom * (event.deltaY < 0 ? 1.25 : 0.8)));
    // Keeps the point under the pointer where it is.
    const x = event.clientX - box.left - box.width / 2;
    const y = event.clientY - box.top - box.height / 2;
    const ratio = next / zoom;
    offset = next === 1 ? { x: 0, y: 0 } : { x: x - (x - offset.x) * ratio, y: y - (y - offset.y) * ratio };
    zoom = next;
  }

  function pan(event: PointerEvent) {
    if (!panning) return;
    offset = { x: event.clientX - panning.x, y: event.clientY - panning.y };
  }

  function seek(seconds: number) {
    time = Math.min(end, Math.max(start, seconds));
  }

  function at(event: PointerEvent): number {
    const box = track!.getBoundingClientRect();
    return Math.min(1, Math.max(0, (event.clientX - box.left) / box.width)) * duration;
  }

  function down(event: PointerEvent) {
    if (!duration) return;
    const seconds = at(event);
    // A handle is grabbed from a few pixels either side of it.
    const reach = (10 / track!.getBoundingClientRect().width) * duration;
    if (Math.abs(seconds - start) <= reach && Math.abs(seconds - start) <= Math.abs(seconds - end)) {
      remember();
      dragging = "start";
    } else if (Math.abs(seconds - end) <= reach) {
      remember();
      dragging = "end";
    } else {
      dragging = "playhead";
    }
    track!.setPointerCapture(event.pointerId);
    move(event);
  }

  function move(event: PointerEvent) {
    if (!dragging) return;
    const seconds = at(event);
    if (dragging === "start") {
      start = Math.min(seconds, end - SHORTEST);
      time = start;
    } else if (dragging === "end") {
      end = Math.max(seconds, start + SHORTEST);
      time = end;
    } else {
      seek(seconds);
    }
  }

  function key(event: KeyboardEvent) {
    const target = event.target as Element;
    if (menu.at || target.closest("dialog")) return;
    // Escape leaves full screen, or the clip, wherever the focus is: a button that was just
    // clicked keeps the focus, and has no use for the key itself.
    if (event.key === "Escape") {
      if (full) setFull(false);
      else player.clip = null;
      event.preventDefault();
      return;
    }
    // Buttons and sliders keep their other keys.
    if (target.closest("button, input")) return;
    if (event.key === "f" || event.key === "F") setFull(!full);
    else if (event.key === "ArrowUp" && previous) player.clip = previous;
    else if (event.key === "ArrowDown" && next) player.clip = next;
    else if (still) return;
    else if (event.key === "z" && event.ctrlKey) undo();
    else if (event.key === "s" || event.key === "S") split();
    else if (event.key === "Delete" || event.key === "Backspace") removePart();
    else if (event.key === " ") toggle();
    else if (event.key === ",") step(-1);
    else if (event.key === ".") step(1);
    else if (event.key === "ArrowLeft") seek(time - 5);
    else if (event.key === "ArrowRight") seek(time + 5);
    else return;
    event.preventDefault();
  }

  /** Keeps the edit as it is now, to come back to. */
  function remember() {
    past.push(JSON.stringify({ start, end, cuts, splits }));
  }

  function undo() {
    const last = past.pop();
    if (!last) return;
    ({ start, end, cuts, splits } = JSON.parse(last));
  }

  /** Divides the clip at the playhead. */
  function split() {
    if (!canSplit) return;
    remember();
    splits.push(time);
  }

  /** Takes out the part the playhead is in. Nothing is written until the clip is saved. */
  function removePart() {
    if (!canRemove || !part) return;
    remember();
    const [from, to] = part;
    cuts.push([from, to]);
    // The splits that marked it off have done their job.
    splits = splits.filter((at) => at < from || at > to);
    time = to < end ? to : from;
  }

  function restore(index: number) {
    remember();
    cuts.splice(index, 1);
  }

  /** Saves what's kept as a new clip. */
  async function save() {
    saving = 0;
    note = null;
    paused = true;
    try {
      const length = kept;
      await editClip(clip.path, keep);
      library.version++;
      cuts = [];
      splits = [];
      past = [];
      start = 0;
      end = duration;
      note = { text: `Saved ${clock(length)} as a new clip`, failed: false };
    } catch (error) {
      note = { text: String(error), failed: true };
    } finally {
      saving = null;
    }
  }

  function share() {
    openShare(clip, trimmed || cuts.length ? keep : null);
  }

  function screenMenu(event: MouseEvent) {
    const items: MenuEntry[] = [];
    if (!still) {
      items.push({ label: paused ? "Play" : "Pause", icon: paused ? PlayIcon : PauseIcon, hint: "Space", action: toggle });
    }
    items.push({
      label: full ? "Exit full screen" : "Full screen",
      icon: full ? WindowedIcon : FullIcon,
      hint: "F",
      action: () => setFull(!full),
    });
    if (!still) items.push({ label: "Audio tracks", icon: MixerIcon, action: () => (mixerOpen = !mixerOpen) });
    items.push("separator", { label: "Copy", icon: CopyIcon, action: copy });
    if (!still) items.push({ label: "Share", icon: ShareIcon, disabled: !canShare, action: share });
    items.push(
      { label: "Show in folder", icon: FolderIcon, action: () => revealClip(clip.path) },
      "separator",
      { label: "Delete", icon: DeleteIcon, action: remove },
    );
    openMenu(event, items);
  }

  function trackMenu(event: MouseEvent) {
    openMenu(event, [
      { label: "Split", icon: CutIcon, hint: "S", disabled: !canSplit, action: split },
      { label: "Remove", icon: RemoveIcon, hint: "Del", disabled: !canRemove, action: removePart },
      { label: "Undo", icon: RestoreIcon, hint: "Ctrl+Z", disabled: !past.length, action: undo },
      "separator",
      { label: "Save", icon: SaveIcon, disabled: !canSave, action: save },
    ]);
  }

  async function copy() {
    try {
      await copyClip(clip.path);
      note = { text: "Copied to clipboard", failed: false };
    } catch (error) {
      note = { text: String(error), failed: true };
    }
  }

  async function remove() {
    paused = true;
    try {
      await deleteClip(clip.path);
      player.clip = null;
      library.version++;
    } catch (error) {
      note = { text: String(error), failed: true };
    }
  }
</script>

<svelte:window onkeydown={key} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="player"
  class:full
  class:idle={full && idle && !paused && !mixerOpen && !menu.at}
  onpointermove={wake}
  onkeydown={wake}
>
  <header>
    <button class="icon" aria-label="Back to clips" {@attach hint("Back to clips")} onclick={() => (player.clip = null)}>
      <BackIcon size={18} />
    </button>
    <div class="title">
      <h2>{clip.name}</h2>
      <small class="numeric">{clip.game ?? kindOf(clip)}, {date.format(clip.modified)}, {fileSize(clip.bytes)}</small>
    </div>
    <div class="tools">
      <button class="icon" aria-label="Previous" {@attach hint("Previous")} disabled={!previous} onclick={() => (player.clip = previous ?? clip)}>
        <PreviousIcon size={18} />
      </button>
      <button class="icon" aria-label="Next" {@attach hint("Next")} disabled={!next} onclick={() => (player.clip = next ?? clip)}>
        <NextIcon size={18} />
      </button>
      <button class="icon" aria-label={full ? "Exit full screen" : "Full screen"} {@attach hint(full ? "Exit full screen" : "Full screen")} onclick={() => setFull(!full)}>
        {#if full}<WindowedIcon size={17} />{:else}<FullIcon size={17} />{/if}
      </button>
      <button class="icon" aria-label="Show in folder" {@attach hint("Show in folder")} onclick={() => revealClip(clip.path)}>
        <FolderIcon size={17} />
      </button>
      <button class="icon" aria-label="Delete" {@attach hint("Delete")} onclick={remove}><DeleteIcon size={17} /></button>
    </div>
  </header>

  {#if still}
    <div
      class="still"
      class:zoomed={zoom > 1}
      role="img"
      aria-label={clip.name}
      onwheel={magnify}
      ondblclick={() => setFull(!full)}
      oncontextmenu={screenMenu}
      onpointerdown={(event) => {
        if (zoom === 1) return;
        (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
        panning = { x: event.clientX - offset.x, y: event.clientY - offset.y };
      }}
      onpointermove={pan}
      onpointerup={() => (panning = null)}
      onpointercancel={() => (panning = null)}
    >
      <img
        src={clipUrl(clip)}
        alt=""
        draggable="false"
        style:translate="{offset.x}px {offset.y}px"
        style:scale={zoom}
      />
    </div>
    <div class="controls">
      <div class="bar">
        <span class="time numeric">{Math.round(zoom * 100)}%</span>
        <span class="note" class:failed={note?.failed} role="status">{note?.text ?? ""}</span>
        <button class="action primary" onclick={copy}><CopyIcon size={16} />Copy</button>
      </div>
    </div>
  {:else}
  <div class="screen" onwheel={turn} oncontextmenu={screenMenu}>
  <!-- svelte-ignore a11y_media_has_caption -->
  <video
    bind:this={video}
    src={clipUrl(clip)}
    bind:duration
    bind:currentTime={time}
    bind:paused
    muted={muted || mixing}
    onloadedmetadata={loaded}
    ontimeupdate={tick}
    onclick={toggle}
    ondblclick={() => setFull(!full)}
    preload="auto"
  ></video>
  <canvas bind:this={picture} hidden></canvas>
  {#if levelShown}
    <div class="level numeric" aria-hidden="true">
      {#if volume === 0}<MutedIcon size={16} />{:else}<VolumeIcon size={16} />{/if}{Math.round(volume * 100)}%
    </div>
  {/if}
  </div>

  <div class="controls">
  <div
    class="track"
    class:dragging
    bind:this={track}
    role="slider"
    tabindex="-1"
    aria-label="Position"
    aria-valuemin={0}
    aria-valuemax={Math.round(duration)}
    aria-valuenow={Math.round(time)}
    aria-valuetext={clock(time)}
    onpointerdown={down}
    onpointermove={move}
    onpointerup={() => (dragging = null)}
    onpointercancel={() => (dragging = null)}
    oncontextmenu={trackMenu}
  >
    <div class="rail"></div>
    <div class="kept" style:left={percent(start)} style:width={percent(end - start)}>
      <span class="handle"></span>
      <span class="handle"></span>
    </div>
    {#each cuts as [from, to], index}
      <button
        class="cut"
        style:left={percent(from)}
        style:width={percent(to - from)}
        aria-label="Bring back {clock(from)} to {clock(to)}"
        {@attach hint("Bring back")}
        onpointerdown={(event) => event.stopPropagation()}
        onclick={() => restore(index)}
        oncontextmenu={(event) =>
          openMenu(event, [{ label: "Bring back", icon: RestoreIcon, action: () => restore(index) }])}
      ></button>
    {/each}
    {#if part && edges.length > 2}
      <div class="part" style:left={percent(part[0])} style:width={percent(part[1] - part[0])}></div>
    {/if}
    {#each splits as at}
      <span class="split" style:left={percent(at)}></span>
    {/each}
    {#each clip.marks as mark}
      <span class="mark" style:left={percent(mark)} {@attach hint(`Bookmark at ${clock(mark)}`)}></span>
    {/each}
    <div class="playhead" style:left={percent(time)}></div>
  </div>

  <Mixer
    {clip}
    {video}
    {volume}
    {muted}
    {duration}
    {time}
    selection={trimmed ? [start, end] : null}
    open={mixerOpen}
    bind:active={mixing}
    onnote={(text, failed) => (note = { text, failed })}
  />

  <div class="bar">
    <button class="icon play" aria-label={paused ? "Play" : "Pause"} {@attach hint(paused ? "Play" : "Pause")} onclick={toggle}>
      {#if paused}<PlayIcon size={18} />{:else}<PauseIcon size={18} />{/if}
    </button>
    <button class="icon step" aria-label="Previous frame" {@attach hint("Previous frame")} onclick={() => step(-1)}>
      <FrameBackIcon size={16} />
    </button>
    <button class="icon step" aria-label="Next frame" {@attach hint("Next frame")} onclick={() => step(1)}>
      <FrameForwardIcon size={16} />
    </button>
    <span class="time numeric">{clock(time)}<span class="total"> / {clock(duration)}</span></span>
    <div class="sound" onwheel={turn}>
      <button class="icon" aria-label={muted ? "Unmute" : "Mute"} {@attach hint(muted ? "Unmute" : "Mute")} onclick={() => (muted = !muted)}>
        {#if muted || volume === 0}<MutedIcon size={17} />{:else}<VolumeIcon size={17} />{/if}
      </button>
      <span class="slide">
        <input
          class="volume"
          type="range"
          min="0"
          max="1"
          step="0.01"
          aria-label="Volume"
          aria-valuetext="{Math.round(volume * 100)}%"
          bind:value={volume}
          oninput={() => (muted = false)}
        />
      </span>
    </div>
    <button
      class="icon"
      aria-label="Audio tracks"
      {@attach hint("Audio tracks")}
      aria-pressed={mixerOpen}
      onclick={() => (mixerOpen = !mixerOpen)}
    >
      <MixerIcon size={17} />
    </button>

    <span class="note" class:failed={note?.failed} role="status">
      {#if saving !== null}
        <progress value={saving} max="1"></progress>
      {:else if note}
        {note.text}
      {:else if trimmed || cuts.length}
        <span class="numeric">{clock(kept)} left</span>
      {/if}
    </span>

    <button class="action" disabled={!canSplit} aria-label="Split" {@attach hint("Split at the playhead (S)")} onclick={split}>
      <CutIcon size={16} /><span class="label">Split</span>
    </button>
    <button class="action" disabled={!canRemove} aria-label="Remove" {@attach hint("Remove this part (Delete)")} onclick={removePart}>
      <RemoveIcon size={16} /><span class="label">Remove</span>
    </button>
    <button
      class="action named"
      disabled={!canSave}
      aria-label="Save"
      {@attach hint("Save as a new clip")}
      onclick={save}
    >
      <SaveIcon size={16} /><span class="label">Save</span>
    </button>
    <button class="action named primary" disabled={!canShare} aria-label="Share" {@attach hint("Share")} onclick={share}>
      <ShareIcon size={16} /><span class="label">Share</span>
    </button>
  </div>
  </div>
  {/if}
</div>

<style>
  .player {
    display: flex;
    flex-direction: column;
    gap: 0.9rem;
    height: 100%;
    min-height: 0;
  }
  /* Full screen: the picture takes the whole screen and the controls lie over it. */
  .player.full {
    position: fixed;
    inset: 0;
    z-index: 20;
    gap: 0;
    background: #000;
  }
  .player.full .screen,
  .player.full .still {
    position: absolute;
    inset: 0;
    border-radius: 0;
  }
  .player.full header,
  .player.full .controls {
    position: absolute;
    z-index: 2;
    transition: opacity 200ms;
  }
  .player.full header {
    inset: 0 0 auto;
    padding: 0.9rem 1.25rem 2rem;
    background: linear-gradient(rgb(0 0 0 / 0.7), transparent);
  }
  /* Everything that edits the clip stays within reach, laid over the bottom of the picture. */
  .controls {
    display: contents;
  }
  .player.full .controls {
    inset: auto 0 0;
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
    padding: 3rem 1.25rem 0.9rem;
    background: linear-gradient(transparent, rgb(0 0 0 / 0.8) 3rem);
    pointer-events: none;
  }
  .player.full .controls > :global(*) {
    pointer-events: auto;
  }
  .player.full :global(.lanes) {
    background: color-mix(in srgb, var(--surface) 90%, transparent);
  }
  .player.idle,
  .player.idle video {
    cursor: none;
  }
  .player.idle header,
  .player.idle .controls {
    opacity: 0;
  }
  .player.idle header,
  .player.idle .controls > :global(*) {
    pointer-events: none;
  }
  .icon:disabled {
    opacity: 0.35;
    cursor: default;
  }

  header {
    display: flex;
    align-items: center;
    gap: 0.75rem;
  }
  .title {
    flex: 1;
    min-width: 0;
  }
  h2 {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--step-1);
    font-weight: 600;
  }
  small {
    color: var(--dim);
    font-size: var(--step--1);
  }
  .tools {
    display: flex;
    gap: 0.25rem;
  }

  .icon {
    display: grid;
    place-items: center;
    flex: none;
    width: 2.25rem;
    height: 2.25rem;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--dim);
  }
  .icon:hover {
    background: var(--raised);
    color: var(--bone);
  }
  .play {
    background: var(--raised);
    color: var(--bone);
  }

  .screen,
  .still {
    flex: 1;
    min-height: 0;
    width: 100%;
    border-radius: 10px;
    background: #000;
  }
  .screen {
    position: relative;
    overflow: hidden;
  }
  .screen video,
  .screen canvas {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
  }
  .screen video {
    object-fit: contain;
  }
  .screen canvas {
    background: #000;
    pointer-events: none;
  }
  .level {
    position: absolute;
    top: 1rem;
    left: 50%;
    z-index: 1;
    translate: -50% 0;
    display: flex;
    align-items: center;
    gap: 0.45rem;
    padding: 0.4rem 0.75rem;
    border-radius: 8px;
    background: rgb(23 19 28 / 0.85);
    font-size: var(--step--1);
    pointer-events: none;
  }
  .still {
    overflow: hidden;
    touch-action: none;
  }
  .still.zoomed {
    cursor: grab;
  }
  .still img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  video {
    cursor: pointer;
  }

  .track {
    position: relative;
    height: 2.25rem;
    cursor: pointer;
    touch-action: none;
  }
  .rail,
  .kept {
    position: absolute;
    top: 0.5rem;
    bottom: 0.5rem;
    border-radius: 5px;
  }
  .rail {
    inset-inline: 0;
    background: var(--surface);
    border: 1px solid var(--line);
  }
  .kept {
    display: flex;
    justify-content: space-between;
    background: color-mix(in srgb, var(--amber) 22%, transparent);
    border: 1px solid var(--amber);
  }
  .handle {
    width: 7px;
    margin: -1px;
    border-radius: 4px;
    background: var(--amber);
    cursor: ew-resize;
  }
  /* The part the playhead is in, once the clip has more than one. */
  .part {
    position: absolute;
    top: 0.5rem;
    bottom: 0.5rem;
    background: color-mix(in srgb, var(--amber) 26%, transparent);
    pointer-events: none;
  }
  .split {
    position: absolute;
    top: 0.3rem;
    bottom: 0.3rem;
    width: 2px;
    margin-left: -1px;
    background: var(--amber);
    pointer-events: none;
  }
  .mark {
    position: absolute;
    top: 0;
    width: 8px;
    height: 8px;
    margin-left: -4px;
    border-radius: 50%;
    background: var(--coral);
    pointer-events: none;
  }
  .cut {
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
    top: 0.15rem;
    bottom: 0.15rem;
    width: 2px;
    margin-left: -1px;
    border-radius: 1px;
    background: var(--bone);
    pointer-events: none;
  }

  .bar {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    container-type: inline-size;
  }
  .sound {
    position: relative;
    display: flex;
    align-items: center;
    gap: 0.35rem;
    flex: none;
  }
  .slide {
    display: flex;
  }
  /* A narrow player keeps every control on one line: the slider comes up over the button. */
  @container (max-width: 640px) {
    .slide {
      position: absolute;
      bottom: calc(100% + 6px);
      left: 50%;
      translate: -50% 0;
      padding: 0.55rem 0.7rem;
      border: 1px solid var(--line);
      border-radius: 8px;
      background: var(--raised);
      box-shadow: 0 8px 24px rgb(0 0 0 / 0.45);
      opacity: 0;
      pointer-events: none;
      transition: opacity 120ms;
    }
    /* Bridges the gap, so that the pointer can travel from the button to the slider. */
    .slide::after {
      content: "";
      position: absolute;
      inset: 100% 0 auto;
      height: 8px;
    }
    .sound:hover .slide,
    .sound:has(:focus-visible) .slide {
      opacity: 1;
      pointer-events: auto;
    }
    .volume {
      width: 7rem;
    }
  }
  /* Save and Share give up their names first: their icons are the familiar ones, and what's
     left of the clip has to stay readable beside them. */
  @container (max-width: 900px) {
    .action.named .label {
      display: none;
    }
  }
  @container (max-width: 700px) {
    .action .label {
      display: none;
    }
  }
  /* The narrowest the window goes: stepping by frames is still on the comma and full stop keys. */
  @container (max-width: 540px) {
    .step,
    .total {
      display: none;
    }
    .action {
      padding-inline: 0.45rem;
    }
  }
  .time {
    flex: none;
    font-size: var(--step--1);
    color: var(--dim);
    white-space: nowrap;
  }
  .volume {
    width: 5rem;
    accent-color: var(--amber);
  }
  .note {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    text-align: right;
    font-size: var(--step--1);
    color: var(--dim);
  }
  .note.failed {
    color: var(--coral);
  }
  progress {
    width: 8rem;
    height: 6px;
    accent-color: var(--amber);
  }

  .action {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    flex: none;
    padding: 0.5rem 0.9rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: transparent;
  }
  .action:hover:not(:disabled) {
    border-color: var(--dim);
  }
  .action.primary {
    border-color: var(--amber);
    background: var(--amber);
    color: var(--ink);
    font-weight: 600;
  }
  .action:disabled {
    opacity: 0.45;
    cursor: default;
  }
</style>
