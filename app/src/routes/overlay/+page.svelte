<script lang="ts">
  import { onMount } from "svelte";
  import StatsIcon from "@lucide/svelte/icons/activity";
  import OpenIcon from "@lucide/svelte/icons/app-window";
  import ScreenshotIcon from "@lucide/svelte/icons/camera";
  import LessIcon from "@lucide/svelte/icons/chevron-left";
  import MoreIcon from "@lucide/svelte/icons/chevron-right";
  import QualityIcon from "@lucide/svelte/icons/gauge";
  import ReplayIcon from "@lucide/svelte/icons/history";
  import ClipsIcon from "@lucide/svelte/icons/images";
  import MicIcon from "@lucide/svelte/icons/mic";
  import SourceIcon from "@lucide/svelte/icons/monitor";
  import LengthIcon from "@lucide/svelte/icons/timer";
  import AudioIcon from "@lucide/svelte/icons/volume-2";
  import CloseIcon from "@lucide/svelte/icons/x";
  import "../../app.css";
  import {
    clipThumbnail,
    clock,
    closeOverlay,
    getState,
    listClips,
    onOverlayEnter,
    onOverlayKey,
    onOverlayLeave,
    onState,
    openMain,
    overlayReady,
    replayLengths,
    saveReplay,
    setSettings,
    bitrates,
    span,
    takeScreenshot,
    toggleDesktopAudio,
    toggleMic,
    toggleRecording,
    type AppState,
    type Clip,
    type PanelKey,
    type Settings,
  } from "$lib/api";

  let app = $state<AppState | null>(null);
  let panel = $state<HTMLElement>();
  /** Slid in. The window is there a moment before and after. */
  let open = $state(false);
  let recent = $state<{ clip: Clip; picture: string }[]>([]);
  let failure = $state("");
  let now = $state(Date.now());
  let recorded = $state<{ seconds: number; at: number; paused: boolean } | null>(null);
  const elapsed = $derived(
    recorded ? recorded.seconds + (recorded.paused ? 0 : Math.max(0, now - recorded.at) / 1000) : 0,
  );

  function accept(state: AppState) {
    const { recordedSeconds, paused } = state.status;
    recorded = recordedSeconds === null ? null : { seconds: recordedSeconds, at: Date.now(), paused };
    app = state;
  }

  async function run(action: () => Promise<unknown>) {
    failure = "";
    try {
      await action();
      accept(await getState());
    } catch (error) {
      failure = String(error);
    }
  }

  const change = (settings: Settings) => run(async () => accept(await setSettings(settings)));

  /** The knob stop closest to the bitrate in use, which may sit between two of them. */
  const nearestBitrate = $derived.by(() => {
    const mbps = app?.output.video.mbps ?? 0;
    return bitrates.reduce((best, stop) => (Math.abs(stop - mbps) < Math.abs(best - mbps) ? stop : best));
  });

  /** The value `by` places along `list` from `current`, stopping at the ends. */
  function step<T>(list: readonly T[], current: T, by: number): T {
    const at = Math.max(0, list.indexOf(current));
    return list[Math.min(list.length - 1, Math.max(0, at + by))];
  }

  async function loadRecent() {
    const clips = (await listClips()).slice(0, 4);
    const pictures = await Promise.all(clips.map((clip) => clipThumbnail(clip).catch(() => "")));
    recent = clips.map((clip, i) => ({ clip, picture: pictures[i] })).filter((item) => item.picture);
  }

  /** The row or thumbnail picked with the arrow keys. */
  let current: HTMLElement | undefined;

  function pick(element: HTMLElement | undefined) {
    current?.removeAttribute("data-current");
    current = element;
    current?.setAttribute("data-current", "");
    current?.scrollIntoView({ block: "nearest" });
  }

  function press(key: PanelKey) {
    if (!panel) return;
    const rows = [...panel.querySelectorAll<HTMLElement>(".row:not(:disabled), .recent button")];
    const at = current ? rows.indexOf(current) : -1;
    const strip = current?.closest(".recent");
    if (key === "up" || key === "down") {
      const by = key === "down" ? 1 : -1;
      let next = at < 0 ? (by > 0 ? 0 : rows.length - 1) : at + by;
      // The thumbnails count as one row.
      while (strip && rows[next]?.closest(".recent") === strip) next += by;
      if (rows[next]) pick(rows[next]);
    } else if (key === "enter") {
      if (current instanceof HTMLButtonElement) current.click();
      else current?.querySelector<HTMLInputElement>("input")?.click();
    } else if (strip) {
      const next = rows[at + (key === "right" ? 1 : -1)];
      if (next?.closest(".recent") === strip) pick(next);
    } else {
      const steps = current?.querySelectorAll<HTMLButtonElement>(".stepper button");
      steps?.[key === "right" ? steps.length - 1 : 0]?.click();
    }
  }

  async function enter() {
    pick(undefined);
    failure = "";
    accept(await getState());
    open = await overlayReady();
    if (open) loadRecent();
  }

  onMount(() => {
    const listeners = [
      onOverlayEnter(enter),
      onOverlayLeave(() => (open = false)),
      onOverlayKey(press),
      onState(accept),
    ];
    // Only once it can hear about it when it's asked to open.
    Promise.all(listeners).then(enter);
    const tick = setInterval(() => {
      if (!open) return;
      now = Date.now();
      getState().then(accept);
    }, 1000);
    return () => {
      clearInterval(tick);
      listeners.forEach((listener) => listener.then((unlisten) => unlisten()));
    };
  });
</script>

{#if app}
  {@const { settings, status } = app}
  {@const keys = settings.hotkeys}
  {@const scopes = settings.gameFeatures ? (["games", "screen"] as const) : (["screen"] as const)}
  {@const scope = settings.source.kind === "games" ? "games" : "screen"}
  <!-- The mouse takes over from the arrow keys as soon as it moves. -->
  <aside bind:this={panel} class:open onpointermove={() => pick(undefined)}>
    <header>
      <h1>Crystoleum</h1>
      <span class="where">{status.game ?? ""}</span>
      <button class="icon" aria-label="Open Crystoleum" title="Open Crystoleum" onclick={() => openMain()}>
        <OpenIcon size={17} />
      </button>
      <button class="icon" aria-label="Close" title="Close" onclick={() => closeOverlay()}>
        <CloseIcon size={18} />
      </button>
    </header>

    {#if recent.length}
      <button class="row" onclick={() => openMain()}>
        <ClipsIcon size={20} />
        <span class="text"><b>Clips</b></span>
        <MoreIcon size={18} />
      </button>
      <div class="recent">
        {#each recent as item (item.clip.path)}
          <button onclick={() => openMain(item.clip.path)} title={item.clip.name}>
            <img src={item.picture} alt="" draggable="false" />
          </button>
        {/each}
      </div>
      <hr />
    {/if}

    <button class="row" disabled={!status.replaying} onclick={() => run(saveReplay)}>
      <ReplayIcon size={20} />
      <span class="text">
        <b>Save replay</b>
        <small>{keys.saveReplay}</small>
      </span>
      <span class="value numeric">
        {status.replaying ? clock(Math.min(status.bufferedSeconds, settings.replaySeconds)) : "Off"}
      </span>
    </button>
    <button class="row" class:live={status.recording} onclick={() => run(toggleRecording)}>
      <span class="dot"></span>
      <span class="text">
        <b>{status.recording ? "Stop recording" : "Record"}</b>
        <small>{keys.toggleRecording}</small>
      </span>
      {#if status.recording}<span class="value numeric">{clock(elapsed)}</span>{/if}
    </button>
    <button class="row" onclick={() => run(takeScreenshot)}>
      <ScreenshotIcon size={20} />
      <span class="text">
        <b>Screenshot</b>
        <small>{keys.screenshot}</small>
      </span>
    </button>

    <hr />

    <label class="row">
      <ReplayIcon size={20} />
      <span class="text"><b>Instant replay</b></span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.replayEnabled}
        disabled={status.recording}
        onchange={(e) => change({ ...settings, replayEnabled: e.currentTarget.checked })}
      />
    </label>
    <div class="row">
      <LengthIcon size={20} />
      <span class="text"><b>Replay length</b></span>
      <span class="stepper">
        <button
          aria-label="Shorter"
          disabled={settings.replaySeconds === replayLengths[0]}
          onclick={() => change({ ...settings, replaySeconds: step(replayLengths, settings.replaySeconds, -1) })}
        >
          <LessIcon size={18} />
        </button>
        <output>{span(settings.replaySeconds)}</output>
        <button
          aria-label="Longer"
          disabled={settings.replaySeconds === replayLengths.at(-1)}
          onclick={() => change({ ...settings, replaySeconds: step(replayLengths, settings.replaySeconds, 1) })}
        >
          <MoreIcon size={18} />
        </button>
      </span>
    </div>
    <div class="row">
      <QualityIcon size={20} />
      <span class="text">
        <b>Bitrate</b>
        <small class="numeric">{app.output.video.height}p, {app.output.video.fps} fps</small>
      </span>
      <span class="stepper">
        <button
          aria-label="Lower"
          disabled={status.recording || app.output.video.mbps <= bitrates[0]}
          onclick={() => change({ ...settings, bitrateMbps: step(bitrates, nearestBitrate, -1) })}
        >
          <LessIcon size={18} />
        </button>
        <output class="numeric">{app.output.video.mbps} Mbps</output>
        <button
          aria-label="Higher"
          disabled={status.recording || app.output.video.mbps >= bitrates[bitrates.length - 1]}
          onclick={() => change({ ...settings, bitrateMbps: step(bitrates, nearestBitrate, 1) })}
        >
          <MoreIcon size={18} />
        </button>
      </span>
    </div>
    {#if scopes.length > 1}
      <div class="row">
        <SourceIcon size={20} />
        <span class="text"><b>Capture</b></span>
        <span class="stepper">
          <button
            aria-label="Game"
            disabled={status.recording || scope === "games"}
            onclick={() => change({ ...settings, source: { kind: "games" } })}
          >
            <LessIcon size={18} />
          </button>
          <output>{scope === "games" ? "Game" : "Desktop"}</output>
          <button
            aria-label="Desktop"
            disabled={status.recording || scope === "screen"}
            onclick={() => change({ ...settings, source: { kind: "screen", monitor: 0 } })}
          >
            <MoreIcon size={18} />
          </button>
        </span>
      </div>
    {/if}

    <label class="row">
      <StatsIcon size={20} />
      <span class="text">
        <b>Statistics</b>
        <small>{keys.stats}</small>
      </span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.stats.enabled}
        onchange={(e) => change({ ...settings, stats: { ...settings.stats, enabled: e.currentTarget.checked } })}
      />
    </label>

    {#if settings.microphone || settings.systemAudio}
      <hr />
    {/if}
    {#if settings.microphone}
      <label class="row">
        <MicIcon size={20} />
        <span class="text">
          <b>Microphone</b>
          <small>{keys.toggleMic}</small>
        </span>
        <input type="checkbox" role="switch" checked={!status.micMuted} onchange={() => run(toggleMic)} />
      </label>
    {/if}
    {#if settings.systemAudio}
      <label class="row">
        <AudioIcon size={20} />
        <span class="text">
          <b>Desktop audio</b>
          <small>{keys.toggleDesktopAudio}</small>
        </span>
        <input type="checkbox" role="switch" checked={!status.desktopMuted} onchange={() => run(toggleDesktopAudio)} />
      </label>
    {/if}

    <footer>
      <span class="failure" role="status">{failure}</span>
      <kbd>↑↓</kbd>
      <kbd>↵</kbd>
      <kbd>Esc</kbd>
    </footer>
  </aside>
{/if}

<style>
  /* As specific as the app's own rule, which paints the whole page. */
  :global(:root),
  :global(body) {
    background: transparent;
    overflow: hidden;
  }

  aside {
    display: flex;
    flex-direction: column;
    /* The window is wider than this by the shadow. */
    width: 400px;
    height: 100vh;
    background: color-mix(in srgb, var(--ink) 94%, transparent);
    box-shadow: 0 0 26px rgb(0 0 0 / 0.65);
    overflow-y: auto;
    translate: calc(-100% - 28px) 0;
    transition: translate 140ms cubic-bezier(0.5, 0, 0.9, 0.5);
  }
  aside.open {
    translate: 0 0;
    transition: translate 200ms cubic-bezier(0.16, 1, 0.3, 1);
  }
  @media (prefers-reduced-motion: reduce) {
    aside,
    aside.open {
      transition: none;
    }
  }

  header {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    padding: 0.9rem 0.9rem 0.9rem 1.25rem;
    background: var(--surface);
    border-bottom: 1px solid var(--line);
  }
  h1 {
    margin: 0;
    font-size: var(--step-1);
    font-weight: 700;
  }
  .where {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    color: var(--dim);
    font-size: var(--step--1);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .icon {
    display: grid;
    place-items: center;
    width: 2.1rem;
    height: 2.1rem;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--dim);
  }
  .icon:hover {
    background: var(--raised);
    color: var(--bone);
  }

  .row {
    display: flex;
    align-items: center;
    gap: 0.95rem;
    min-height: 3.5rem;
    padding: 0.5rem 1.25rem;
    border: 0;
    background: transparent;
    color: var(--dim);
    text-align: left;
  }
  button.row:hover:not(:disabled),
  label.row:hover,
  .row:global([data-current]) {
    background: var(--surface);
  }
  button.row:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .text {
    display: grid;
    flex: 1;
    min-width: 0;
  }
  .text b {
    color: var(--bone);
    font-weight: 500;
  }
  .text small {
    font-size: var(--step--1);
  }
  .value {
    color: var(--bone);
    font-size: var(--step--1);
  }
  .dot {
    flex: none;
    width: 12px;
    height: 12px;
    margin: 0 4px;
    border-radius: 50%;
    background: var(--coral);
  }
  .live .dot {
    border-radius: 3px;
  }
  .live .value {
    color: var(--coral);
  }

  .stepper {
    display: flex;
    align-items: center;
    color: var(--bone);
  }
  .stepper output {
    min-width: 6.5rem;
    text-align: center;
    font-size: var(--step--1);
  }
  .stepper button {
    display: grid;
    place-items: center;
    width: 1.9rem;
    height: 1.9rem;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--dim);
  }
  .stepper button:hover:not(:disabled) {
    background: var(--raised);
    color: var(--bone);
  }
  .stepper button:disabled {
    opacity: 0.3;
    cursor: default;
  }

  .recent {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 0.5rem;
    padding: 0.1rem 1.25rem 1rem;
  }
  .recent button {
    padding: 0;
    border: 0;
    border-radius: 5px;
    overflow: hidden;
    background: var(--surface);
    aspect-ratio: 16 / 9;
  }
  .recent img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .recent button:hover,
  .recent button:global([data-current]) {
    outline: 2px solid var(--amber);
  }

  hr {
    width: calc(100% - 2.5rem);
    margin: 0.5rem 1.25rem;
    border: 0;
    border-top: 1px solid var(--line);
  }

  footer {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    margin-top: auto;
    padding: 0.9rem 1.25rem;
    color: var(--dim);
    font-size: var(--step--1);
  }
  .failure {
    flex: 1;
    color: var(--coral);
  }
  kbd {
    padding: 0.1rem 0.45rem;
    border: 1px solid var(--line);
    border-radius: 5px;
    font: inherit;
  }
</style>
