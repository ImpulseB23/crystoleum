<script lang="ts">
  import { hint } from "$lib/hints.svelte";
  import { onMount } from "svelte";
  import FilmIcon from "@lucide/svelte/icons/film";
  import GamepadIcon from "@lucide/svelte/icons/gamepad-2";
  import CameraIcon from "@lucide/svelte/icons/camera";
  import PauseIcon from "@lucide/svelte/icons/pause";
  import PlayIcon from "@lucide/svelte/icons/play";
  import DriveIcon from "@lucide/svelte/icons/hard-drive";
  import BrowseIcon from "@lucide/svelte/icons/folder-open";
  import { disable, enable, isEnabled } from "@tauri-apps/plugin-autostart";
  import { open } from "@tauri-apps/plugin-dialog";
  import MicIcon from "@lucide/svelte/icons/mic";
  import MicOffIcon from "@lucide/svelte/icons/mic-off";
  import MonitorIcon from "@lucide/svelte/icons/monitor";
  import SettingsIcon from "@lucide/svelte/icons/settings";
  import VideoIcon from "@lucide/svelte/icons/video";
  import VolumeIcon from "@lucide/svelte/icons/volume-2";
  import VolumeOffIcon from "@lucide/svelte/icons/volume-x";
  import "../app.css";
  import Clips from "$lib/Clips.svelte";
  import Loop from "$lib/Loop.svelte";
  import Meter from "$lib/Meter.svelte";
  import MuteDialog from "$lib/MuteDialog.svelte";
  import Capture from "$lib/Capture.svelte";
  import GameIcon from "$lib/GameIcon.svelte";
  import Games from "$lib/Games.svelte";
  import SettingsPanel from "$lib/Settings.svelte";
  import TitleBar from "$lib/TitleBar.svelte";
  import PatchNotes from "$lib/PatchNotes.svelte";
  import UpdateScreen from "$lib/UpdateScreen.svelte";
  import Tour, { type Step } from "$lib/Tour.svelte";
  import { announceUpdate } from "$lib/whatsNew.svelte";
  import {
    audioLevels,
    clock,
    fileSize,
    getState,
    listClips,
    onFailed,
    onOpenClip,
    takePendingClip,
    onSaved,
    onScreenshot,
    onState,
    previewFrame,
    resetSettings,
    saveReplay,
    setSettings,
    takeScreenshot,
    toggleDesktopAudio,
    toggleMic,
    togglePause,
    toggleRecording,
    type Action,
    type AppState,
    type Clip,
    type Settings,
  } from "$lib/api";
  import { library, player } from "$lib/clipStore.svelte";
  import { updates, watchUpdates } from "$lib/updates.svelte";

  onMount(watchUpdates);

  let app = $state<AppState | null>(null);
  let clips = $state<Clip[]>([]);
  let view = $state<"clips" | "capture" | "games" | "settings">("clips");
  let busy = $state(false);
  let muting = $state(false);
  let message = $state<{ text: string; failed: boolean } | null>(null);
  // The length of the recording as last reported, and when: the clock runs on from there.
  let recorded = $state<{ seconds: number; at: number; paused: boolean } | null>(null);
  /** Counts the clips saved since the window opened; the knob answers each one. */
  let saves = $state(0);
  let now = $state(Date.now());
  const elapsed = $derived(
    recorded ? recorded.seconds + (recorded.paused ? 0 : Math.max(0, now - recorded.at) / 1000) : 0,
  );
  let messageTimer: ReturnType<typeof setTimeout> | undefined;

  const sound = $derived.by(() => {
    if (!app) return "";
    const { systemAudio, microphone } = app.settings;
    const mic = app.status.micMuted ? "Microphone (muted)" : "Microphone";
    if (systemAudio && microphone) return `Desktop, ${mic}`;
    if (systemAudio) return "Desktop";
    return microphone ? mic : "Off";
  });

  // The level meters: read often while audio is being captured and the window is in view.
  let levels = $state({ desktop: 0, microphone: 0 });
  const capturing = $derived(app?.status.capturing ?? false);
  $effect(() => {
    if (!capturing) {
        levels = { desktop: 0, microphone: 0 };
        return;
    }
    // Each step is drawn as it is: a glide between them would have the window redrawn at the
    // screen's full rate for as long as there's sound.
    const timer = setInterval(async () => {
      if (document.hidden) return;
      const [desktop, microphone] = await audioLevels();
      // Peaks fall back gradually so short ones can still be read.
      const next = {
        desktop: Math.max(desktop, levels.desktop * 0.85),
        microphone: Math.max(microphone, levels.microphone * 0.85),
      };
      // Nothing is written while it stays silent, so nothing is redrawn.
      const silent = next.desktop < 1e-4 && next.microphone < 1e-4;
      if (!silent) levels = next;
      else if (levels.desktop || levels.microphone) levels = { desktop: 0, microphone: 0 };
    }, 40);
    return () => clearInterval(timer);
  });

  // A live picture of the game or window being captured. The desktop is already in view.
  let screen = $state<HTMLCanvasElement>();
  let live = $state(false);
  const previewing = $derived(capturing && app?.settings.source.kind !== "screen");
  $effect(() => {
    const canvas = screen;
    const context = canvas?.getContext("2d");
    if (!previewing || !canvas || !context) return;
    let stopped = false;
    let last = 0;
    // Animation frames stop while the window is hidden or covered, and the preview with them.
    const draw = async (now: number) => {
      if (stopped) return;
      if (now - last >= 31) {
        last = now;
        const bytes = await previewFrame().catch(() => null);
        if (stopped) return;
        if (bytes?.byteLength) {
          const picture = await createImageBitmap(new Blob([bytes], { type: "image/jpeg" }));
          if (canvas.width !== picture.width || canvas.height !== picture.height) {
            canvas.width = picture.width;
            canvas.height = picture.height;
          }
          context.drawImage(picture, 0, 0);
          picture.close();
          live = true;
        }
      }
      requestAnimationFrame(draw);
    };
    requestAnimationFrame(draw);
    return () => {
      stopped = true;
      live = false;
    };
  });

  // A shortcut is only advertised if it actually registered.
  const saveKeyError = $derived(app?.hotkeyErrors.find((e) => e.action === "saveReplay"));
  // What capture is writing, in bytes a second, measured over what the replay holds.
  const rate = $derived(
    app && app.status.bufferedSeconds >= 3 ? app.status.bufferedBytes / app.status.bufferedSeconds : null,
  );

  const played = $derived.by(() => {
    const latest: Record<string, number> = {};
    for (const clip of clips) {
      if (clip.game) latest[clip.game] = Math.max(latest[clip.game] ?? 0, clip.modified);
    }
    return latest;
  });

  // The shortcuts that work, for the clips page to show while it has nothing else to.
  const shortcuts = $derived.by(() => {
    if (!app) return [];
    const { hotkeys } = app.settings;
    const failed = new Set(app.hotkeyErrors.map((e) => e.action));
    return [
      { action: "saveReplay", keys: hotkeys.saveReplay, label: "Save replay" },
      { action: "toggleRecording", keys: hotkeys.toggleRecording, label: "Record" },
      { action: "screenshot", keys: hotkeys.screenshot, label: "Screenshot" },
    ].filter((s) => s.keys && !failed.has(s.action as Action));
  });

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
  $effect(() => {
    if (library.notice) {
      say(library.notice);
      library.notice = null;
    }
  });

  function say(text: string, failed = false) {
    message = { text, failed };
    clearTimeout(messageTimer);
    messageTimer = setTimeout(() => (message = null), failed ? 8000 : 4000);
  }

  function accept(state: AppState) {
    const { recordedSeconds, paused } = state.status;
    recorded = recordedSeconds === null ? null : { seconds: recordedSeconds, at: Date.now(), paused };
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

  let autostart = $state(false);
  const settingUp = $derived(app ? !app.settings.welcomed : false);
  $effect(() => {
    if (settingUp) isEnabled().then((enabled) => (autostart = enabled));
  });

  async function setAutostart(enabled: boolean) {
    await (enabled ? enable() : disable());
    autostart = await isEnabled();
  }

  async function browse(settings: Settings) {
    const folder = await open({ directory: true, defaultPath: settings.outputDir });
    if (typeof folder === "string") change({ ...settings, outputDir: folder });
  }

  async function reset() {
    try {
      accept(await resetSettings());
      clips = await listClips();
    } catch (error) {
      say(String(error), true);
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

  /** The stops of the tour a new user gets once, each pointing at the real control. */
  function tourSteps(settings: Settings): Step[] {
    const steps: Step[] = [
      {
        target: ".loop",
        title: "Instant replay",
        lines: ["Click to save what it holds.", "Hold to turn it on or off.", "Scroll to change its length."],
        keys: settings.hotkeys.saveReplay,
      },
      {
        target: ".controls",
        title: "Record",
        lines: ["Starts and stops a recording.", "Below it: screenshot, microphone and desktop audio."],
        keys: settings.hotkeys.toggleRecording,
      },
    ];
    if (settings.gameFeatures) {
      steps.push({
        target: "aside .scope",
        title: "Game or Desktop",
        lines: ["Game records only the game's window.", "Desktop records the whole screen."],
      });
    }
    steps.push(
      {
        target: "nav",
        title: "Clips",
        lines: ["Everything you save shows up here.", "Open a clip to play, trim and share it."],
        before: () => (view = "clips"),
      },
      {
        title: "Overlay",
        lines: ["The same controls, over your game."],
        keys: settings.hotkeys.overlay,
      },
    );
    return steps;
  }

  /** Opens the clip another window asked for, such as a thumbnail clicked in the overlay. */
  async function showPending() {
    const path = await takePendingClip();
    if (!path) return;
    clips = await listClips();
    const clip = clips.find((c) => c.path === path);
    if (!clip) return;
    view = "clips";
    player.clip = clip;
  }

  onMount(() => {
    showPending();
    getState().then((state) => {
      accept(state);
      announceUpdate(state.settings.toured);
    });
    listClips().then((list) => (clips = list));
    const tick = setInterval(() => {
      now = Date.now();
      // Keeps the buffer fill current. Nothing runs while the window is closed.
      if (!document.hidden) getState().then(accept);
    }, 1000);
    const stops = [
      onState(accept),
      onOpenClip(showPending),
      onSaved(async (saved) => {
        saves++;
        say(`Saved ${clock(saved.seconds)}`);
        clips = await listClips();
      }),
      onScreenshot(async () => {
        say("Screenshot saved");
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
        <h2 id="welcome-title">Set up Crystoleum</h2>
        <p>Capture starts after setup.</p>
        <div class="setup">
          <div class="setting">
            <span>Capture</span>
            <div class="scope" role="radiogroup" aria-label="Capture">
              <button
                role="radio"
                aria-checked={settings.source.kind === "games"}
                onclick={() => change({ ...settings, source: { kind: "games" } })}
              >
                <GamepadIcon size={16} />Game
              </button>
              <button
                role="radio"
                aria-checked={settings.source.kind === "screen"}
                onclick={() => change({ ...settings, source: { kind: "screen", monitor: 0 } })}
              >
                <MonitorIcon size={16} />Desktop
              </button>
            </div>
          </div>
          <label class="setting">
            <span>Instant replay</span>
            <input
              type="checkbox"
              role="switch"
              checked={settings.replayEnabled}
              onchange={(e) => change({ ...settings, replayEnabled: e.currentTarget.checked })}
            />
          </label>
          <label class="setting">
            <span>Microphone</span>
            <input
              type="checkbox"
              role="switch"
              checked={settings.microphone}
              onchange={(e) => change({ ...settings, microphone: e.currentTarget.checked })}
            />
          </label>
          <div class="setting">
            <span class="where">
              Output folder
              <small>{settings.outputDir}</small>
            </span>
            <button class="browse" aria-label="Browse" {@attach hint("Browse")} onclick={() => browse(settings)}>
              <BrowseIcon size={17} />
            </button>
          </div>
          <label class="setting">
            <span>Start with Windows</span>
            <input
              type="checkbox"
              role="switch"
              checked={autostart}
              onchange={(e) => setAutostart(e.currentTarget.checked)}
            />
          </label>
          <div class="setting">
            <span>Save replay</span>
            {#if saveKeyError}
              <span class="taken">{saveKeyError.keys}: {saveKeyError.message.toLowerCase()}</span>
            {:else}
              <kbd>{settings.hotkeys.saveReplay}</kbd>
            {/if}
          </div>
        </div>
        <div class="choices">
          <button class="primary" onclick={() => change({ ...settings, welcomed: true })}>Done</button>
        </div>
      </div>
    </div>
  {/if}
  {#if settings.welcomed && !settings.toured}
    <Tour steps={tourSteps(settings)} ondone={() => change({ ...settings, toured: true })} />
  {/if}
  <PatchNotes />
  <UpdateScreen />
  <TitleBar recording={status.recording ? elapsed : null} paused={status.paused} />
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
        locked={status.recording}
        onsave={() => run(saveReplay)}
        ontoggle={() => change({ ...settings, replayEnabled: !settings.replayEnabled })}
        onlength={(replaySeconds) => change({ ...settings, replaySeconds })}
      />

      <div class="controls">
        <button class="record" class:on={status.recording} disabled={busy} onclick={() => run(toggleRecording)}>
          <span class="dot"></span>
          {#if status.recording}
            Stop recording
            <span class="elapsed numeric">{clock(elapsed)}</span>
          {:else}
            Start recording
          {/if}
        </button>
        <div class="tools">
          {#if status.recording}
            {@const label = status.paused ? "Resume recording" : "Pause recording"}
            <button aria-label={label} {@attach hint(label)} aria-pressed={status.paused} disabled={busy} onclick={() => run(togglePause)}>
              {#if status.paused}<PlayIcon size={18} />{:else}<PauseIcon size={18} />{/if}
            </button>
          {/if}
          <button aria-label="Take screenshot" {@attach hint("Take screenshot")} disabled={busy} onclick={() => run(takeScreenshot)}>
            <CameraIcon size={18} />
          </button>
          {#if settings.microphone}
            {@const label = status.micMuted ? "Unmute microphone" : "Mute microphone"}
            <button aria-label={label} {@attach hint(label)} aria-pressed={status.micMuted} onclick={() => run(toggleMic)}>
              {#if status.micMuted}<MicOffIcon size={18} />{:else}<MicIcon size={18} />{/if}
            </button>
          {/if}
          {#if settings.systemAudio}
            {@const label = status.desktopMuted ? "Unmute desktop audio" : "Mute desktop audio"}
            <button class:muted={status.desktopMuted} aria-label={label} {@attach hint(label)} aria-pressed={status.desktopMuted} onclick={() => (status.desktopMuted ? run(toggleDesktopAudio) : (muting = true))}>
              {#if status.desktopMuted}<VolumeOffIcon size={18} />{:else}<VolumeIcon size={18} />{/if}
            </button>
          {/if}
        </div>
      </div>

      {#if settings.gameFeatures}
      <div class="scope" role="radiogroup" aria-label="Capture">
        <button
          role="radio"
          aria-checked={settings.source.kind === "games"}
          disabled={status.recording}
          onclick={() => change({ ...settings, source: { kind: "games" } })}
        >
          <GamepadIcon size={16} />Game
        </button>
        <button
          role="radio"
          aria-checked={settings.source.kind === "screen"}
          disabled={status.recording}
          onclick={() => change({ ...settings, source: { kind: "screen", monitor: 0 } })}
        >
          <MonitorIcon size={16} />Desktop
        </button>
      </div>
      {/if}

      <section class="now" aria-label="Capture">
        {#if previewing}
          <canvas class="preview" class:live bind:this={screen} aria-label="What's being captured"></canvas>
        {/if}
        {#if status.video}
          <div class="line">
            <MonitorIcon size={16} />
            <div class="stack">
              <span>{status.source}</span>
              <small class="numeric" {@attach hint(status.video.encoder.replace(/ MFT$/, ""))}>
                {status.video.width} × {status.video.height}, {status.video.fps} fps
              </small>
            </div>
          </div>
          {#if status.game}
            <div class="line">
              <GameIcon name={status.game} />
              <span>{status.game}</span>
            </div>
          {/if}
          {#if settings.systemAudio}
            <div class="line" class:muted={status.desktopMuted} {@attach hint("Desktop audio")}>
              {#if status.desktopMuted}
                <VolumeOffIcon size={16} />
                <div class="stack">
                  <span>Desktop audio muted</span>
                  {#if settings.keepMutedHours}
                    <small>Kept for {settings.keepMutedHours === 1 ? "1 hour" : settings.keepMutedHours === 168 ? "7 days" : `${settings.keepMutedHours} hours`}</small>
                  {/if}
                </div>
              {:else}
                <VolumeIcon size={16} />
                <Meter level={levels.desktop} label="Desktop audio" />
              {/if}
            </div>
          {/if}
          {#if settings.microphone}
            <div class="line quiet" {@attach hint("Microphone")}>
              {#if status.micMuted}
                <MicOffIcon size={16} />
                <span>Microphone muted</span>
              {:else}
                <MicIcon size={16} />
                <Meter level={levels.microphone} label="Microphone" />
              {/if}
            </div>
          {/if}
        {/if}
        {#if app.diskFree !== null}
          <div class="line">
            <DriveIcon size={16} />
            <div class="stack">
              <span class="numeric">{fileSize(app.diskFree)} free</span>
              {#if rate !== null}<small class="numeric">{fileSize(rate * 60)}/min now</small>{/if}
            </div>
          </div>
        {/if}
      </section>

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
        {#if settings.gameFeatures}
          <button aria-current={view === "games"} onclick={() => (view = "games")}><GamepadIcon size={16} />Games</button>
        {/if}
        <button aria-current={view === "settings"} onclick={() => (view = "settings")}>
          <SettingsIcon size={16} />Settings{#if app.hotkeyErrors.length}<span class="flag" {@attach hint("A shortcut needs attention")}></span>{:else if updates.status === "ready"}<span class="flag" {@attach hint("Update ready")}></span>{/if}
        </button>
      </nav>
      <div class="scroll">
        {#key view}
        <div class="page">
        {#if view === "clips"}
          <Clips {clips} folder={settings.outputDir} {shortcuts} />
        {:else if view === "capture"}
          <Capture {settings} output={app.output} {rate} recording={status.recording} onchange={change} />
        {:else if view === "games" && settings.gameFeatures}
          <Games {settings} running={status.game} {played} onchange={change} />
        {:else}
          <SettingsPanel
            {settings}
            hotkeyErrors={app.hotkeyErrors}
            recording={status.recording}
            onchange={change}
            onreset={reset}
          />
        {/if}
        </div>
        {/key}
      </div>
    </section>
  </main>
  <MuteDialog bind:open={muting} onconfirm={() => run(toggleDesktopAudio)} />
{/if}

<style>
  main {
    display: grid;
    grid-template-columns: 340px 1fr;
    grid-template-rows: minmax(0, 1fr);
    min-height: 0;
  }

  /* The panel takes on the colour of what capture is doing: amber while a replay is kept,
     coral while recording. */
  aside {
    --glow: transparent;
    display: flex;
    flex-direction: column;
    gap: 1rem;
    padding: 1.25rem 1.5rem;
    overflow-y: auto;
    background:
      radial-gradient(circle at 50% 9.5rem, color-mix(in srgb, var(--glow) 13%, transparent), transparent 17rem),
      var(--surface);
    border-right: 1px solid var(--line);
    transition: --glow 600ms ease;
  }
  /* When the window is short the panel scrolls: nothing in it is squeezed away. */
  aside > :global(*) {
    flex-shrink: 0;
  }
  @media (max-height: 780px) {
    aside {
      --dial: 176px;
      gap: 0.75rem;
      padding-block: 1rem;
    }
  }
  /* The live picture of a game takes room too. */
  aside:has(.preview.live) {
    --dial: 176px;
    gap: 0.75rem;
    padding-block: 1rem;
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
  /* The player fills the page instead of scrolling it. */
  .scroll:has(:global(.player)) {
    overflow: hidden;
  }
  .page:has(:global(.player)) {
    height: 100%;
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
    flex-direction: column;
    gap: 0.6rem;
  }
  .tools {
    display: flex;
    gap: 0.6rem;
  }
  .tools button {
    flex: 1;
    justify-content: center;
  }
  .tools .muted {
    border-color: var(--coral);
    color: var(--coral);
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
  .scope {
    display: grid;
    grid-template-columns: 1fr 1fr;
    border: 1px solid var(--line);
    border-radius: 8px;
    overflow: hidden;
  }
  .scope button {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 0.5rem;
    padding: 0.5rem;
    border: 0;
    background: transparent;
    color: var(--dim);
    font-size: var(--step--1);
  }
  .scope button + button {
    border-left: 1px solid var(--line);
  }
  .scope button[aria-checked="true"] {
    background: var(--raised);
    color: var(--bone);
  }
  .scope button:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .now {
    display: flex;
    flex-direction: column;
    gap: 0.85rem;
    padding: 0.95rem 1rem;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: color-mix(in srgb, var(--ink) 55%, transparent);
  }
  .preview {
    display: none;
    width: 100%;
    border-radius: 6px;
    background: #000;
  }
  .preview.live {
    display: block;
  }
  .line {
    display: grid;
    grid-template-columns: 1.25rem minmax(0, 1fr);
    align-items: center;
    gap: 0.75rem;
    font-size: var(--step--1);
  }
  .line > :global(svg) {
    color: var(--dim);
  }
  .line span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .stack {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .stack small {
    color: var(--dim);
    font-size: 0.75rem;
  }
  .line.muted,
  .line.muted > :global(svg) {
    color: var(--coral);
  }
  .line.quiet {
    color: var(--dim);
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
  .setup {
    margin-top: 1rem;
  }
  .setting {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    padding: 0.6rem 0;
    border-bottom: 1px solid var(--line);
  }
  .setting .scope {
    width: 13rem;
  }
  .where {
    display: grid;
    min-width: 0;
  }
  .where small {
    color: var(--dim);
    overflow-wrap: anywhere;
  }
  .browse {
    flex: none;
    padding: 0.4rem 0.9rem;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: transparent;
  }
  .browse:hover {
    border-color: var(--dim);
  }
  .setting kbd {
    padding: 0.15rem 0.5rem;
    border: 1px solid var(--line);
    border-radius: 5px;
    font: inherit;
  }
  .taken {
    color: var(--coral);
    font-size: var(--step--1);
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
  @media (max-width: 920px) {
    .scroll {
      padding-inline: 1.25rem;
    }
  }
</style>
