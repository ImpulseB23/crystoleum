<script lang="ts">
  import { onMount } from "svelte";
  import CpuIcon from "@lucide/svelte/icons/cpu";
  import FilmIcon from "@lucide/svelte/icons/film";
  import GamepadIcon from "@lucide/svelte/icons/gamepad-2";
  import GaugeIcon from "@lucide/svelte/icons/gauge";
  import MicIcon from "@lucide/svelte/icons/mic";
  import MicOffIcon from "@lucide/svelte/icons/mic-off";
  import MonitorIcon from "@lucide/svelte/icons/monitor";
  import FrameIcon from "@lucide/svelte/icons/proportions";
  import SettingsIcon from "@lucide/svelte/icons/settings";
  import VideoIcon from "@lucide/svelte/icons/video";
  import VolumeIcon from "@lucide/svelte/icons/volume-2";
  import "../app.css";
  import Clips from "$lib/Clips.svelte";
  import Loop from "$lib/Loop.svelte";
  import Capture from "$lib/Capture.svelte";
  import Games from "$lib/Games.svelte";
  import SettingsPanel from "$lib/Settings.svelte";
  import TitleBar from "$lib/TitleBar.svelte";
  import {
    clock,
    getState,
    megabytes,
    listClips,
    span,
    onFailed,
    onSaved,
    onState,
    saveReplay,
    setSettings,
    toggleMic,
    toggleRecording,
    type AppState,
    type Clip,
    type Settings,
  } from "$lib/api";
  import { library } from "$lib/clipStore.svelte";

  let app = $state<AppState | null>(null);
  let clips = $state<Clip[]>([]);
  let view = $state<"clips" | "capture" | "games" | "settings">("clips");
  let busy = $state(false);
  let message = $state<{ text: string; failed: boolean } | null>(null);
  let recordingSince = $state<number | null>(null);
  /** Counts the clips saved since the window opened; the knob answers each one. */
  let saves = $state(0);
  let now = $state(Date.now());
  let messageTimer: ReturnType<typeof setTimeout> | undefined;

  const qualityName = $derived(
    app ? app.settings.quality[0].toUpperCase() + app.settings.quality.slice(1) : "",
  );
  const sound = $derived.by(() => {
    if (!app) return "";
    const { systemAudio, microphone } = app.settings;
    const mic = app.status.micMuted ? "Microphone (muted)" : "Microphone";
    if (systemAudio && microphone) return `Desktop, ${mic}`;
    if (systemAudio) return "Desktop";
    return microphone ? mic : "Off";
  });

  // A shortcut is only advertised if it actually registered.
  const saveKeyError = $derived(app?.hotkeyErrors.find((e) => e.action === "saveReplay"));
  const saveKey = $derived(app && !saveKeyError ? app.settings.hotkeys.saveReplay : "");

  // Reload after a clip is renamed or deleted.
  $effect(() => {
    if (library.version > 0) listClips().then((list) => (clips = list));
  });
  $effect(() => {
    if (library.failure) {
      say(library.failure, true);
      library.failure = null;
    }
  });

  function say(text: string, failed = false) {
    message = { text, failed };
    clearTimeout(messageTimer);
    messageTimer = setTimeout(() => (message = null), failed ? 8000 : 4000);
  }

  function accept(state: AppState) {
    if (state.status.recording && recordingSince === null) recordingSince = Date.now();
    if (!state.status.recording) recordingSince = null;
    app = state;
  }

  async function run(action: () => Promise<void>) {
    busy = true;
    try {
      await action();
    } catch {
      // The backend also emits "failed", which is what shows the message.
    } finally {
      busy = false;
    }
  }

  async function change(settings: Settings) {
    try {
      accept(await setSettings(settings));
      clips = await listClips();
    } catch (error) {
      say(String(error), true);
    }
  }

  onMount(() => {
    getState().then(accept);
    listClips().then((list) => (clips = list));
    const tick = setInterval(() => {
      now = Date.now();
      // Keeps the buffer fill current. Nothing runs while the window is closed.
      if (!document.hidden) getState().then(accept);
    }, 1000);
    const stops = [
      onState(accept),
      onSaved(async (saved) => {
        saves++;
        say(`Saved ${clock(saved.seconds)}`);
        clips = await listClips();
      }),
      onFailed((text) => say(text, true)),
    ];
    return () => {
      clearInterval(tick);
      for (const stop of stops) stop.then((unlisten) => unlisten());
    };
  });
</script>

{#if app}
  {@const { settings, status } = app}
  {#if !settings.welcomed}
    <div class="welcome" role="dialog" aria-labelledby="welcome-title">
      <div>
        <h2 id="welcome-title">Instant replay is on</h2>
        <p>
          Iterum keeps the last {span(settings.replaySeconds)} of your screen. Nothing is saved until you
          save a replay.
        </p>
        <div class="choices">
          <button onclick={() => change({ ...settings, welcomed: true, replayEnabled: false })}>Turn off</button>
          <button class="primary" onclick={() => change({ ...settings, welcomed: true })}>OK</button>
        </div>
      </div>
    </div>
  {/if}
  <TitleBar recording={status.recording ? (now - (recordingSince ?? now)) / 1000 : null} />
  <main>
    <aside class:replaying={status.replaying} class:recording={status.recording}>
      <Loop
        {saves}
        seconds={settings.replaySeconds}
        buffered={status.bufferedSeconds}
        bytes={status.bufferedBytes}
        capturing={status.replaying}
        waiting={status.waiting}
        limited={status.replayLimited}
        {busy}
        onsave={() => run(saveReplay)}
        onlength={(replaySeconds) => change({ ...settings, replaySeconds })}
      />

      <div class="controls">
        <button class="record" class:on={status.recording} disabled={busy} onclick={() => run(toggleRecording)}>
          <span class="dot"></span>
          {#if status.recording}
            Stop recording
            <span class="elapsed numeric">{clock((now - (recordingSince ?? now)) / 1000)}</span>
          {:else}
            Start recording
          {/if}
        </button>
        {#if settings.microphone}
          {@const micLabel = status.micMuted ? "Unmute microphone" : "Mute microphone"}
          <button class="mic" aria-pressed={status.micMuted} aria-label={micLabel} title={micLabel} onclick={() => run(toggleMic)}>
            {#if status.micMuted}<MicOffIcon size={18} />{:else}<MicIcon size={18} />{/if}
          </button>
        {/if}
      </div>

      {#if status.video}
        <dl class="facts">
          {#if status.source}
            <dt title="Source"><MonitorIcon size={15} aria-label="Source" /></dt>
            <dd>{status.source}</dd>
          {/if}
          <dt title="Video"><FrameIcon size={15} aria-label="Video" /></dt>
          <dd class="numeric">{status.video.width} × {status.video.height} at {status.video.fps} fps</dd>
          <dt title="Quality"><GaugeIcon size={15} aria-label="Quality" /></dt>
          <dd class="numeric">{qualityName}, {megabytes(app.quality.current.mbps, 60)}/min max</dd>
          {#if status.game}
            <dt title="Game"><GamepadIcon size={15} aria-label="Game" /></dt>
            <dd>{status.game}</dd>
          {/if}
          <dt title="Audio"><VolumeIcon size={15} aria-label="Audio" /></dt>
          <dd>{sound}</dd>
          <dt title="Encoder"><CpuIcon size={15} aria-label="Encoder" /></dt>
          <dd>{status.video.encoder.replace(/ MFT$/, "")}</dd>
        </dl>
      {/if}

      <p class="status" class:failed={message?.failed || status.error || saveKeyError} role="status">
        {#if message}
          {message.text}
        {:else if status.error}
          Capture failed: {status.error}
        {:else if saveKeyError}
          <button class="link" onclick={() => (view = "settings")}>
            {saveKeyError.keys}: {saveKeyError.message.toLowerCase()}
          </button>
        {/if}
      </p>
    </aside>

    <section class="content">
      <nav aria-label="Sections">
        <button aria-current={view === "clips"} onclick={() => (view = "clips")}><FilmIcon size={16} />Clips</button>
        <button aria-current={view === "capture"} onclick={() => (view = "capture")}><VideoIcon size={16} />Capture</button>
        <button aria-current={view === "games"} onclick={() => (view = "games")}><GamepadIcon size={16} />Games</button>
        <button aria-current={view === "settings"} onclick={() => (view = "settings")}>
          <SettingsIcon size={16} />Settings{#if app.hotkeyErrors.length}<span class="flag" title="A shortcut needs attention"></span>{/if}
        </button>
      </nav>
      <div class="scroll">
        {#key view}
        <div class="page">
        {#if view === "clips"}
          <Clips {clips} folder={settings.outputDir} {saveKey} />
        {:else if view === "capture"}
          <Capture {settings} quality={app.quality} recording={status.recording} onchange={change} />
        {:else if view === "games"}
          <Games {settings} onchange={change} />
        {:else}
          <SettingsPanel {settings} hotkeyErrors={app.hotkeyErrors} onchange={change} />
        {/if}
        </div>
        {/key}
      </div>
    </section>
  </main>
{/if}

<style>
  main {
    display: grid;
    grid-template-columns: 340px 1fr;
    min-height: 0;
  }

  /* The panel takes on the colour of what capture is doing: amber while a replay is kept,
     coral while recording. */
  aside {
    --glow: transparent;
    display: flex;
    flex-direction: column;
    gap: 1.5rem;
    padding: 1.5rem 1.75rem;
    background:
      radial-gradient(circle at 50% 11rem, color-mix(in srgb, var(--glow) 13%, transparent), transparent 17rem),
      var(--surface);
    border-right: 1px solid var(--line);
    transition: --glow 600ms ease;
  }
  aside.replaying {
    --glow: var(--amber);
  }
  aside.recording {
    --glow: var(--coral);
  }

  .page {
    animation: arrive 160ms ease-out;
  }
  @keyframes arrive {
    from {
      opacity: 0;
      translate: 0 6px;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .page {
      animation: none;
    }
    aside {
      transition: none;
    }
  }

  .controls {
    display: flex;
    gap: 0.6rem;
  }
  .record {
    flex: 1;
  }
  .controls button {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    padding: 0.7rem 0.9rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--ink);
    text-align: left;
  }
  .controls button:hover:not(:disabled) {
    border-color: var(--dim);
  }
  .controls button:disabled {
    opacity: 0.6;
    cursor: default;
  }

  .dot {
    width: 0.7rem;
    aspect-ratio: 1;
    border-radius: 50%;
    background: var(--coral);
  }
  .record.on {
    border-color: var(--coral);
  }
  .record.on .dot {
    border-radius: 2px;
  }
  .elapsed {
    margin-left: auto;
    color: var(--coral);
  }
  .mic[aria-pressed="true"] {
    color: var(--dim);
  }

  .facts {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 0.3rem 1rem;
    margin: 0;
    font-size: var(--step--1);
  }
  dt {
    display: flex;
    align-items: center;
    color: var(--dim);
  }
  dd {
    margin: 0;
  }

  .link {
    padding: 0;
    border: 0;
    background: transparent;
    color: inherit;
    text-align: left;
    text-decoration: underline;
    text-underline-offset: 3px;
  }

  .welcome {
    position: fixed;
    inset: var(--titlebar) 0 0;
    z-index: 10;
    display: grid;
    place-items: center;
    background: rgb(13 10 16 / 0.7);
  }
  .welcome > div {
    width: min(26rem, calc(100vw - 3rem));
    padding: 1.5rem;
    border: 1px solid var(--line);
    border-radius: 12px;
    background: var(--surface);
  }
  .welcome h2 {
    margin-bottom: 0.5rem;
    font-size: var(--step-2);
    font-weight: 600;
  }
  .welcome p {
    color: var(--dim);
  }
  .choices {
    display: flex;
    justify-content: flex-end;
    gap: 0.5rem;
    margin-top: 1.25rem;
  }
  .choices button {
    padding: 0.5rem 1rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: transparent;
  }
  .choices .primary {
    border-color: var(--amber);
    background: var(--amber);
    color: var(--ink);
    font-weight: 600;
  }

  .status {
    margin-top: auto;
    min-height: 2.9em;
    font-size: var(--step--1);
    color: var(--dim);
  }
  .status.failed {
    color: var(--coral);
  }

  .content {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  nav {
    display: flex;
    gap: 1.5rem;
    padding: 1.5rem 2rem 0;
  }
  nav button {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
    padding: 0 0 0.6rem;
    border: 0;
    border-bottom: 2px solid transparent;
    background: transparent;
    font-size: var(--step-1);
    color: var(--dim);
  }
  nav button[aria-current="true"] {
    color: var(--bone);
    border-color: var(--amber);
  }
  .flag {
    position: absolute;
    top: 0.15rem;
    right: -0.6rem;
    width: 0.4rem;
    aspect-ratio: 1;
    border-radius: 50%;
    background: var(--coral);
  }
  .scroll {
    flex: 1;
    overflow-y: auto;
    padding: 1.5rem 2rem;
  }
</style>
