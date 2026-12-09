<script lang="ts">
  import VolumeIcon from "@lucide/svelte/icons/volume-2";
  import MutedIcon from "@lucide/svelte/icons/volume-x";
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { clipTracks, mixClip, type Clip } from "./api";
  import { library } from "./clipStore.svelte";

  interface Props {
    clip: Clip;
    video: HTMLVideoElement | undefined;
    /** The player's own volume and mute, applied on top of every track. */
    volume: number;
    muted: boolean;
    /** The panel is showing. */
    open: boolean;
    /** True once the tracks play through here; the player then silences the video's own sound. */
    active: boolean;
    onnote: (text: string, failed: boolean) => void;
  }
  let { clip, video, volume, muted, open, active = $bindable(), onnote }: Props = $props();

  interface Line {
    name: string;
    /** 1 is as recorded. */
    level: number;
    muted: boolean;
  }
  let lines = $state<Line[]>([]);
  let failed = $state("");
  let busy = $state(false);
  const gains = $derived(lines.map((line) => (line.muted ? 0 : line.level)));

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
      // The clip may have changed while its tracks were being split.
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
      lines = tracks.map((track) => ({ name: track.name, level: 1, muted: false }));
      active = true;
      follow();
    } catch (error) {
      failed = String(error);
    }
  }

  // A clip recorded with separate tracks always plays through the mixer, so nothing is missing
  // from what you hear. Any other clip does once the panel is opened.
  const wanted = $derived(open || clip.tracks.length > 1);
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

  $effect(() => {
    gains.forEach((value, i) => {
      if (players[i]) players[i].gain.gain.value = value;
    });
    if (master) master.gain.value = muted ? 0 : volume;
  });

  async function save() {
    busy = true;
    try {
      await mixClip(clip.path, gains);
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
  <div class="mixer" role="group" aria-label="Audio tracks">
    {#if failed}
      <p class="failed">{failed}</p>
    {:else if !lines.length}
      <p>Reading tracks</p>
    {:else}
      <div class="lines">
        {#each lines as line}
          <div class="line">
            <button
              class="mute"
              aria-label={line.muted ? `Unmute ${line.name}` : `Mute ${line.name}`}
              aria-pressed={line.muted}
              onclick={() => (line.muted = !line.muted)}
            >
              {#if line.muted || line.level === 0}<MutedIcon size={16} />{:else}<VolumeIcon size={16} />{/if}
            </button>
            <span class="name" title={line.name}>{line.name}</span>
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
        {/each}
      </div>
      <button class="save" disabled={busy || gains.every((gain) => gain === 0)} onclick={save}>Save copy</button>
    {/if}
  </div>
{/if}

<style>
  .mixer {
    display: flex;
    align-items: flex-end;
    gap: 1rem;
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
  .lines {
    flex: 1;
    display: grid;
    gap: 0.3rem;
    min-width: 0;
  }
  .line {
    display: grid;
    grid-template-columns: auto minmax(4rem, 10rem) minmax(5rem, 1fr) 3rem;
    align-items: center;
    gap: 0.6rem;
  }
  .mute {
    display: grid;
    place-items: center;
    width: 1.9rem;
    height: 1.9rem;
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
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--step--1);
  }
  input {
    width: 100%;
    min-width: 0;
    accent-color: var(--amber);
  }
  output {
    font-size: var(--step--1);
    color: var(--dim);
    text-align: right;
  }
  .save {
    flex: none;
    padding: 0.4rem 0.8rem;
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
