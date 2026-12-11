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
  import BackIcon from "@lucide/svelte/icons/arrow-left";
  import CloseIcon from "@lucide/svelte/icons/x";
  import { fly } from "svelte/transition";
  import "../../app.css";
  import "$lib/overlay/overlay.css";
  import ClipPage from "$lib/overlay/ClipPage.svelte";
  import Gallery from "$lib/overlay/Gallery.svelte";
  import Thumbnail from "$lib/overlay/Thumbnail.svelte";
  import { act, move } from "$lib/overlay/keys";
  import {
    clock,
    closeOverlay,
    getState,
    listClips,
    onOverlayEnter,
    onOverlayKey,
    onOverlayLeave,
    onSaved,
    onScreenshot,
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
  let clips = $state<Clip[]>([]);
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

  const loadClips = async () => (clips = await listClips());

  /** A page slid in over the one before it. `picked` is what the arrow keys had picked on it. */
  interface Page {
    id: number;
    name: "main" | "clips" | "clip";
    path?: string;
    picked?: HTMLElement;
  }
  let pages = $state.raw<Page[]>([{ id: 0, name: "main" }]);
  let opened = 0;
  const top = $derived(pages[pages.length - 1]);

  function go(name: Page["name"], path?: string) {
    pages = [...pages, { id: ++opened, name, path }];
  }
  function back() {
    if (pages.length > 1) pages = pages.slice(0, -1);
    else closeOverlay();
  }
  const openClip = (clip: Clip) => go("clip", clip.path);

  function pick(element: HTMLElement | undefined) {
    top.picked?.removeAttribute("data-current");
    top.picked = element;
    element?.setAttribute("data-current", "");
    element?.scrollIntoView({ block: "nearest" });
  }

  function press(key: PanelKey) {
    if (key === "escape") return back();
    const page = panel?.querySelector<HTMLElement>(`[data-page="${top.id}"]`);
    if (!page) return;
    const current = top.picked?.isConnected ? top.picked : undefined;
    const next = key === "enter" ? undefined : move(page, current, key);
    if (next) pick(next);
    else if (current && key !== "up" && key !== "down") act(current, key);
  }

  async function enter() {
    failure = "";
    accept(await getState());
    open = await overlayReady();
    if (open) loadClips();
  }

  function leave() {
    open = false;
    // Out of sight by then: the next time starts on the first page again.
    setTimeout(() => {
      if (open) return;
      pages = pages.slice(0, 1);
      pick(undefined);
    }, 200);
  }

  onMount(() => {
    document.documentElement.classList.add("over");
    const listeners = [
      onOverlayEnter(enter),
      onOverlayLeave(leave),
      onOverlayKey(press),
      onState(accept),
      onSaved(() => open && loadClips()),
      onScreenshot(() => open && loadClips()),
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

  const time = new Intl.DateTimeFormat(undefined, { weekday: "long", hour: "2-digit", minute: "2-digit" });
</script>

{#if app}
  {@const { status } = app}
  <!-- The mouse takes over from the arrow keys as soon as it moves. -->
  <aside bind:this={panel} class:open onpointermove={() => pick(undefined)}>
    {#each pages as page (page.id)}
      {@const clip = clips.find((c) => c.path === page.path)}
      <section
        class="page"
        data-page={page.id}
        class:under={page !== top}
        inert={page !== top}
        transition:fly={{ x: page.id ? "100%" : 0, opacity: 1, duration: page.id ? 180 : 0 }}
      >
        <header>
          {#if page.name === "main"}
            <h1>Crystoleum</h1>
            <span class="where">{status.game ?? ""}</span>
            <button class="icon" aria-label="Open Crystoleum" title="Open Crystoleum" onclick={() => openMain()}>
              <OpenIcon size="1.25rem" />
            </button>
          {:else}
            <button class="icon" aria-label="Back" onclick={back}><BackIcon size="1.35rem" /></button>
            <h1>{page.name === "clips" ? "Clips" : clip ? time.format(clip.modified) : ""}</h1>
            <span class="where">{clip?.game ?? ""}</span>
          {/if}
          <button class="icon" aria-label="Close" onclick={() => closeOverlay()}>
            <CloseIcon size="1.35rem" />
          </button>
        </header>
        <div class="body">
          {#if page.name === "main"}
            {@render main(app)}
          {:else if page.name === "clips"}
            <Gallery {clips} onopen={openClip} />
          {:else if clip}
            <ClipPage
              {clip}
              open={open && page === top}
              onchanged={loadClips}
              ondeleted={() => {
                back();
                loadClips();
              }}
            />
          {/if}
        </div>
      </section>
    {/each}
  </aside>
{/if}

{#snippet main({ settings, status, output }: AppState)}
  {@const keys = settings.hotkeys}
  {@const scopes = settings.gameFeatures ? (["games", "screen"] as const) : (["screen"] as const)}
  {@const scope = settings.source.kind === "games" ? "games" : "screen"}
    {#if clips.length}
      <button class="row" onclick={() => go("clips")}>
        <ClipsIcon size="1.35rem" />
        <span class="text"><b>Clips</b></span>
        <MoreIcon size="1.25rem" />
      </button>
      <div class="grid recent">
        {#each clips.filter((clip) => clip.kind !== "shared").slice(0, 4) as clip (clip.path)}
          <Thumbnail {clip} onopen={openClip} />
        {/each}
      </div>
      <hr />
    {/if}

    <button class="row" disabled={!status.replaying} onclick={() => run(saveReplay)}>
      <ReplayIcon size="1.35rem" />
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
      <ScreenshotIcon size="1.35rem" />
      <span class="text">
        <b>Screenshot</b>
        <small>{keys.screenshot}</small>
      </span>
    </button>

    <hr />

    <label class="row">
      <ReplayIcon size="1.35rem" />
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
      <LengthIcon size="1.35rem" />
      <span class="text"><b>Replay length</b></span>
      <span class="stepper">
        <button
          aria-label="Shorter"
          disabled={settings.replaySeconds === replayLengths[0]}
          onclick={() => change({ ...settings, replaySeconds: step(replayLengths, settings.replaySeconds, -1) })}
        >
          <LessIcon size="1.25rem" />
        </button>
        <output>{span(settings.replaySeconds)}</output>
        <button
          aria-label="Longer"
          disabled={settings.replaySeconds === replayLengths.at(-1)}
          onclick={() => change({ ...settings, replaySeconds: step(replayLengths, settings.replaySeconds, 1) })}
        >
          <MoreIcon size="1.25rem" />
        </button>
      </span>
    </div>
    <div class="row">
      <QualityIcon size="1.35rem" />
      <span class="text">
        <b>Bitrate</b>
        <small class="numeric">{output.video.height}p, {output.video.fps} fps</small>
      </span>
      <span class="stepper">
        <button
          aria-label="Lower"
          disabled={status.recording || output.video.mbps <= bitrates[0]}
          onclick={() => change({ ...settings, bitrateMbps: step(bitrates, nearestBitrate, -1) })}
        >
          <LessIcon size="1.25rem" />
        </button>
        <output class="numeric">{output.video.mbps} Mbps</output>
        <button
          aria-label="Higher"
          disabled={status.recording || output.video.mbps >= bitrates[bitrates.length - 1]}
          onclick={() => change({ ...settings, bitrateMbps: step(bitrates, nearestBitrate, 1) })}
        >
          <MoreIcon size="1.25rem" />
        </button>
      </span>
    </div>
    {#if scopes.length > 1}
      <div class="row">
        <SourceIcon size="1.35rem" />
        <span class="text"><b>Capture</b></span>
        <span class="stepper">
          <button
            aria-label="Game"
            disabled={status.recording || scope === "games"}
            onclick={() => change({ ...settings, source: { kind: "games" } })}
          >
            <LessIcon size="1.25rem" />
          </button>
          <output>{scope === "games" ? "Game" : "Desktop"}</output>
          <button
            aria-label="Desktop"
            disabled={status.recording || scope === "screen"}
            onclick={() => change({ ...settings, source: { kind: "screen", monitor: 0 } })}
          >
            <MoreIcon size="1.25rem" />
          </button>
        </span>
      </div>
    {/if}

    <label class="row">
      <StatsIcon size="1.35rem" />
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
        <MicIcon size="1.35rem" />
        <span class="text">
          <b>Microphone</b>
          <small>{keys.toggleMic}</small>
        </span>
        <input type="checkbox" role="switch" checked={!status.micMuted} onchange={() => run(toggleMic)} />
      </label>
    {/if}
    {#if settings.systemAudio}
      <label class="row">
        <AudioIcon size="1.35rem" />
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
{/snippet}

<style>
  aside {
    position: relative;
    width: 34rem;
    height: 100vh;
    background: color-mix(in srgb, var(--ink) 94%, transparent);
    box-shadow: 0 0 1.4rem rgb(0 0 0 / 0.65);
    overflow: hidden;
    translate: -36rem 0;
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

  /* Pages are see-through like the panel, so the one below moves out of the way. */
  .page {
    transition: translate 180ms cubic-bezier(0.22, 1, 0.36, 1);
  }
  .page.under {
    translate: -100% 0;
  }

  .recent {
    grid-template-columns: repeat(4, 1fr);
    padding-top: 0.5rem;
    padding-bottom: 0.6rem;
  }
  .dot {
    flex: none;
    width: 0.85rem;
    height: 0.85rem;
    margin: 0 0.25rem;
    border-radius: 50%;
    background: var(--coral);
  }
  .live .dot {
    border-radius: 3px;
  }
  .live .value {
    color: var(--coral);
  }

  footer {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin-top: auto;
    padding: 0.9rem 1.25rem 0.4rem;
    color: var(--dim);
    font-size: 0.875rem;
  }
  footer .failure {
    flex: 1;
  }
  kbd {
    padding: 0.1rem 0.45rem;
    border: 1px solid var(--line);
    border-radius: 5px;
    font: inherit;
  }
</style>
