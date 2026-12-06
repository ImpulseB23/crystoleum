<script lang="ts">
  import { onMount } from "svelte";
  import "../app.css";
  import Clips from "$lib/Clips.svelte";
  import Loop from "$lib/Loop.svelte";
  import SettingsPanel from "$lib/Settings.svelte";
  import {
    clock,
    getState,
    listClips,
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

  let app = $state<AppState | null>(null);
  let clips = $state<Clip[]>([]);
  let view = $state<"clips" | "settings">("clips");
  let busy = $state(false);
  let message = $state<{ text: string; failed: boolean } | null>(null);
  let recordingSince = $state<number | null>(null);
  let now = $state(Date.now());
  let messageTimer: ReturnType<typeof setTimeout> | undefined;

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
    const tick = setInterval(() => (now = Date.now()), 500);
    const stops = [
      onState(accept),
      onSaved(async (saved) => {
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
  <main>
    <aside>
      <h1>Iterum</h1>

      <Loop
        seconds={settings.replaySeconds}
        capturing={status.capturing && settings.replayEnabled}
        recording={status.recording}
        {busy}
        onsave={() => run(saveReplay)}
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
          <button class="mic" aria-pressed={status.micMuted} onclick={() => run(toggleMic)}>
            {status.micMuted ? "Microphone muted" : "Microphone on"}
          </button>
        {/if}
      </div>

      <p class="status" class:failed={message?.failed || status.error} role="status">
        {#if message}
          {message.text}
        {:else if status.error}
          Capture couldn't start: {status.error}
        {:else if status.capturing}
          Running quietly. Close this window any time.
        {/if}
      </p>
    </aside>

    <section class="content">
      <nav aria-label="Sections">
        <button aria-current={view === "clips"} onclick={() => (view = "clips")}>Clips</button>
        <button aria-current={view === "settings"} onclick={() => (view = "settings")}>
          Settings{#if app.hotkeyErrors.length}<span class="flag" title="A shortcut needs attention"></span>{/if}
        </button>
      </nav>
      <div class="scroll">
        {#if view === "clips"}
          <Clips {clips} folder={settings.outputDir} saveKey={settings.hotkeys.saveReplay} />
        {:else}
          <SettingsPanel
            {settings}
            recording={status.recording}
            hotkeyErrors={app.hotkeyErrors}
            onchange={change}
          />
        {/if}
      </div>
    </section>
  </main>
{/if}

<style>
  main {
    display: grid;
    grid-template-columns: 340px 1fr;
    height: 100vh;
  }

  aside {
    display: flex;
    flex-direction: column;
    gap: 1.5rem;
    padding: 1.5rem 1.75rem;
    background: var(--surface);
    border-right: 1px solid var(--line);
  }

  h1 {
    font-size: var(--step-2);
    font-weight: 700;
    font-variation-settings: "wdth" 80;
    letter-spacing: 0.01em;
  }

  .controls {
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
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
