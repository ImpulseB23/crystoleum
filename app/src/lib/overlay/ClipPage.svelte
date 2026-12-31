<script lang="ts">
  import { hint } from "../hints.svelte";
  import LessIcon from "@lucide/svelte/icons/chevron-left";
  import MoreIcon from "@lucide/svelte/icons/chevron-right";
  import CopyIcon from "@lucide/svelte/icons/copy";
  import PauseIcon from "@lucide/svelte/icons/pause";
  import PlayIcon from "@lucide/svelte/icons/play";
  import BackIcon from "@lucide/svelte/icons/rotate-ccw";
  import ForwardIcon from "@lucide/svelte/icons/rotate-cw";
  import EditIcon from "@lucide/svelte/icons/scissors";
  import ShareIcon from "@lucide/svelte/icons/share-2";
  import LookIcon from "@lucide/svelte/icons/sparkles";
  import StarIcon from "@lucide/svelte/icons/star";
  import DeleteIcon from "@lucide/svelte/icons/trash";
  import HeardIcon from "@lucide/svelte/icons/volume-2";
  import MutedIcon from "@lucide/svelte/icons/volume-x";
  import { untrack } from "svelte";
  import {
    clipTracks,
    clipUrl,
    clock,
    copyClip,
    deleteClip,
    exportClip,
    fileSize,
    listCodecs,
    montageClip,
    onShareProgress,
    openMain,
    setFavourite,
    sharePlan,
    type Clip,
    type ShareLevel,
    type TrackFile,
  } from "../api";
  import { smooth } from "../smooth";
  import { playTracks } from "../trackPlayback";

  interface Props {
    clip: Clip;
    /** The panel is on screen: nothing plays on while it's away. */
    open: boolean;
    onchanged: () => void;
    ondeleted: () => void;
  }
  let { clip, open, onchanged, ondeleted }: Props = $props();

  const still = $derived(clip.kind === "screenshot");

  let video = $state<HTMLVideoElement>();
  let picture = $state<HTMLCanvasElement>();
  let time = $state(0);
  let duration = $state(0);
  let paused = $state(true);
  $effect(() => {
    if (video && picture) return smooth(picture, video, "contain");
  });
  $effect(() => {
    if (!open) paused = true;
  });

  // The tracks of a clip that also has the mix of them can be left out one by one.
  const tracked = $derived(clip.mixed && clip.tracks.length > 1);
  let heard = $state(untrack(() => clip.tracks.map(() => true)));
  const custom = $derived(tracked && heard.some((on) => !on));
  const silent = $derived(tracked && heard.every((on) => !on));
  // The video only plays the mix, so once a track is off they're played one by one instead.
  let files = $state.raw<TrackFile[]>([]);
  let asked = false;
  $effect(() => {
    if (!custom || asked) return;
    asked = true;
    clipTracks(clip.path).then(
      // A microphone is heard the way the clip's own mix has it.
      (tracks) => (files = tracks.map((t) => (clip.processed && t.voiced ? { ...t, path: t.voiced } : t))),
      (error) => (note = { text: String(error), failed: true }),
    );
  });
  $effect(() => {
    if (!video || !custom || !files.length) return;
    return playTracks(files, video, (track) => (heard[track] ? 1 : 0), () => 1);
  });

  const skip = (by: number) => (time = Math.min(duration, Math.max(0, time + by)));

  let bar = $state<HTMLElement>();
  let scrubbing = $state(false);
  function scrub(event: PointerEvent) {
    const box = bar!.getBoundingClientRect();
    time = Math.min(1, Math.max(0, (event.clientX - box.left) / box.width)) * duration;
  }

  // The same choices as in the main window's share dialog, which remembers them here too.
  const LEVEL_KEY = "crystoleum.shareLevel";
  const levels: { value: ShareLevel; label: string }[] = [
    { value: "original", label: "Original" },
    { value: "high", label: "High" },
    { value: "balanced", label: "Balanced" },
    { value: "small", label: "Small" },
    { value: "smallest", label: "Smallest" },
  ];
  let level = $state(
    Math.max(
      0,
      levels.findIndex((l) => l.value === (localStorage.getItem(LEVEL_KEY) ?? "balanced")),
    ),
  );
  let codec = $state<"h264" | "av1">("h264");
  $effect(() => {
    if (localStorage.getItem("crystoleum.shareFormat") !== "av1") return;
    listCodecs().then((list) => (codec = list.includes("av1") ? "av1" : "h264"));
  });

  const MONTAGE_KEY = "crystoleum.montage";
  let montage = $state(localStorage.getItem(MONTAGE_KEY) === "on");

  let bytes = $state<number | null>(null);
  $effect(() => {
    if (still) return;
    const { path } = clip;
    const { value } = levels[level];
    bytes = null;
    let current = true;
    sharePlan(path, value, [], codec).then(
      (plan) => {
        if (current) bytes = plan.bytes;
      },
      () => {},
    );
    return () => (current = false);
  });

  function stepLevel(by: number) {
    level = Math.min(levels.length - 1, Math.max(0, level + by));
    localStorage.setItem(LEVEL_KEY, levels[level].value);
    note = null;
  }

  let progress = $state<number | null>(null);
  let note = $state<{ text: string; failed: boolean } | null>(null);
  $effect(() => {
    const stop = onShareProgress((fraction) => {
      if (progress !== null) progress = fraction;
    });
    return () => void stop.then((unlisten) => unlisten());
  });

  async function copy() {
    if (progress !== null) return;
    note = null;
    try {
      if (still) {
        await copyClip(clip.path);
      } else {
        progress = 0;
        const kept = custom ? heard.map((on) => (on ? 1 : 0)) : undefined;
        const copy = montage
          ? await montageClip(clip.path, [], false, false, kept)
          : await exportClip(clip.path, levels[level].value, [], codec, false, kept);
        await copyClip(copy.path);
      }
      note = { text: "Copied to clipboard", failed: false };
    } catch (error) {
      note = { text: String(error), failed: true };
    } finally {
      progress = null;
    }
  }

  async function star() {
    await setFavourite(clip.path, !clip.favourite);
    onchanged();
  }

  /** Pressed once already: the next press deletes. */
  let sure = $state(false);
  async function remove() {
    if (!sure) {
      sure = true;
      return;
    }
    try {
      // The file can't be moved while it's playing.
      video?.removeAttribute("src");
      video?.load();
      await deleteClip(clip.path);
      ondeleted();
    } catch (error) {
      sure = false;
      note = { text: String(error), failed: true };
    }
  }
</script>

<div class="stage">
  {#if still}
    <img src={clipUrl(clip)} alt="" draggable="false" />
  {:else}
    <!-- svelte-ignore a11y_media_has_caption -->
    <video
      bind:this={video}
      src={clipUrl(clip)}
      bind:currentTime={time}
      bind:duration
      bind:paused
      autoplay
      muted={custom && files.length > 0}
      onclick={() => (paused = !paused)}
    ></video>
    <canvas bind:this={picture} hidden></canvas>
  {/if}
</div>

{#if !still}
  <!-- The row below does the same from the keyboard. -->
  <div
    class="bar"
    bind:this={bar}
    role="presentation"
    onpointerdown={(event) => {
      scrubbing = true;
      bar!.setPointerCapture(event.pointerId);
      scrub(event);
    }}
    onpointermove={(event) => scrubbing && scrub(event)}
    onpointerup={() => (scrubbing = false)}
  >
    <span style:width="{duration ? (time / duration) * 100 : 0}%"></span>
  </div>
  <div class="row">
    <span class="text numeric">{clock(time)} / {clock(duration || 0)}</span>
    <span class="stepper">
      <button aria-label="Back 5 seconds" {@attach hint("Back 5 seconds")} onclick={() => skip(-5)}><BackIcon size="1.25rem" /></button>
      <button data-main aria-label={paused ? "Play" : "Pause"} onclick={() => (paused = !paused)}>
        {#if paused}<PlayIcon size="1.5rem" fill="currentColor" />{:else}<PauseIcon size="1.5rem" fill="currentColor" />{/if}
      </button>
      <button aria-label="Forward 5 seconds" {@attach hint("Forward 5 seconds")} onclick={() => skip(5)}><ForwardIcon size="1.25rem" /></button>
    </span>
  </div>
  {#if tracked}
    <hr />
    {#each clip.tracks as name, track}
      <label class="row">
        {#if heard[track]}<HeardIcon size="1.35rem" />{:else}<MutedIcon size="1.35rem" />{/if}
        <span class="text"><b>{name}</b></span>
        <input
          type="checkbox"
          role="switch"
          checked={heard[track]}
          onchange={(e) => {
            heard[track] = e.currentTarget.checked;
            note = null;
          }}
        />
      </label>
    {/each}
  {/if}
  <hr />
  <label class="row">
    <LookIcon size="1.35rem" />
    <span class="text"><b>Montage look</b></span>
    <input
      type="checkbox"
      role="switch"
      checked={montage}
      disabled={progress !== null}
      onchange={(e) => {
        montage = e.currentTarget.checked;
        localStorage.setItem(MONTAGE_KEY, montage ? "on" : "off");
        note = null;
      }}
    />
  </label>
  {#if !montage}
  <div class="row">
    <ShareIcon size="1.35rem" />
    <span class="text">
      <b>Compression</b>
      <small class="numeric">{bytes === null ? " " : fileSize(bytes)}</small>
    </span>
    <span class="stepper">
      <button aria-label="Less" disabled={level === 0 || progress !== null} onclick={() => stepLevel(-1)}>
        <LessIcon size="1.25rem" />
      </button>
      <output>{levels[level].label}</output>
      <button
        aria-label="More"
        disabled={level === levels.length - 1 || progress !== null}
        onclick={() => stepLevel(1)}
      >
        <MoreIcon size="1.25rem" />
      </button>
    </span>
  </div>
  {/if}
{/if}
<button class="row" disabled={silent} onclick={copy}>
  <CopyIcon size="1.35rem" />
  <span class="text">
    <b>Copy</b>
    {#if progress !== null}
      <progress value={progress} max="1"></progress>
    {:else if note}
      <small class:failure={note.failed} role="status">{note.text}</small>
    {/if}
  </span>
</button>
<label class="row">
  <StarIcon size="1.35rem" />
  <span class="text"><b>Favourite</b></span>
  <input type="checkbox" role="switch" checked={clip.favourite} onchange={star} />
</label>
{#if !still}
  <button class="row" onclick={() => openMain(clip.path)}>
    <EditIcon size="1.35rem" />
    <span class="text"><b>Edit in Crystoleum</b></span>
  </button>
{/if}
<hr />
<button class="row delete" class:sure onclick={remove}>
  <DeleteIcon size="1.35rem" />
  <span class="text"><b>{sure ? "Confirm delete" : "Delete"}</b></span>
</button>

<style>
  .stage {
    position: relative;
    flex: none;
    margin-top: -0.5rem;
    background: #000;
    aspect-ratio: 16 / 9;
  }
  .stage > * {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  canvas {
    pointer-events: none;
  }
  .bar {
    flex: none;
    /* Taller than it looks, to be easy to hit. */
    padding: 0.5rem 0;
    margin-top: -0.25rem;
    cursor: pointer;
    background: linear-gradient(var(--line), var(--line)) center / 100% 0.3rem no-repeat;
  }
  .bar span {
    display: block;
    height: 0.3rem;
    background: var(--amber);
  }
  progress {
    width: 100%;
    height: 0.35rem;
    margin-top: 0.35rem;
    accent-color: var(--amber);
  }
  .delete.sure,
  .delete.sure b {
    color: var(--coral);
  }
</style>
