<script lang="ts">
  import HotkeyInput from "./HotkeyInput.svelte";
  import { span, type Quality, type Settings } from "./api";

  interface Props {
    settings: Settings;
    recording: boolean;
    hotkeyErrors: string[];
    onchange: (settings: Settings) => void;
  }
  let { settings, recording, hotkeyErrors, onchange }: Props = $props();

  const lengths = [15, 30, 60, 120, 300, 600, 1200];
  const qualities: { value: Quality; label: string; note: string }[] = [
    { value: "medium", label: "Medium", note: "Smallest files" },
    { value: "high", label: "High", note: "Good for most games" },
    { value: "ultra", label: "Ultra", note: "Closest to what you saw" },
  ];

  function set<K extends keyof Settings>(key: K, value: Settings[K]) {
    onchange({ ...settings, [key]: value });
  }

  function setHotkey(key: keyof Settings["hotkeys"], value: string) {
    onchange({ ...settings, hotkeys: { ...settings.hotkeys, [key]: value } });
  }

  // Editable copy that snaps back whenever the saved folder changes.
  let folder = $derived(settings.outputDir);
</script>

<div class="settings">
  {#if recording}
    <p class="notice">Video and audio settings are locked while a recording is running.</p>
  {/if}

  <section>
    <h2>Instant replay</h2>
    <label class="row">
      <span>
        Keep the last few minutes ready to save
        <small>Changing video or audio settings empties what's been kept so far.</small>
      </span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.replayEnabled}
        disabled={recording}
        onchange={(e) => set("replayEnabled", e.currentTarget.checked)}
      />
    </label>
    <label class="row">
      <span>Length</span>
      <select
        value={settings.replaySeconds}
        disabled={recording || !settings.replayEnabled}
        onchange={(e) => set("replaySeconds", Number(e.currentTarget.value))}
      >
        {#each lengths as seconds}
          <option value={seconds}>{span(seconds)}</option>
        {/each}
      </select>
    </label>
  </section>

  <section>
    <h2>Video</h2>
    <div class="row">
      <span>Quality</span>
      <div class="choice" role="radiogroup" aria-label="Quality">
        {#each qualities as q}
          <button
            role="radio"
            aria-checked={settings.quality === q.value}
            title={q.note}
            disabled={recording}
            onclick={() => set("quality", q.value)}
          >
            {q.label}
          </button>
        {/each}
      </div>
    </div>
    <div class="row">
      <span>Frame rate</span>
      <div class="choice" role="radiogroup" aria-label="Frame rate">
        {#each [30, 60, 120] as fps}
          <button
            class="numeric"
            role="radio"
            aria-checked={settings.fps === fps}
            disabled={recording}
            onclick={() => set("fps", fps)}
          >
            {fps}
          </button>
        {/each}
      </div>
    </div>
    <label class="row">
      <span>
        Record stretched resolutions stretched
        <small>A 4:3 game fills the frame like it does on your monitor, with no black bars.</small>
      </span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.stretch}
        disabled={recording}
        onchange={(e) => set("stretch", e.currentTarget.checked)}
      />
    </label>
    <label class="row">
      <span>Show the mouse cursor</span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.cursor}
        disabled={recording}
        onchange={(e) => set("cursor", e.currentTarget.checked)}
      />
    </label>
  </section>

  <section>
    <h2>Audio</h2>
    <label class="row">
      <span>Everything you hear</span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.systemAudio}
        disabled={recording}
        onchange={(e) => set("systemAudio", e.currentTarget.checked)}
      />
    </label>
    <label class="row">
      <span>Your microphone</span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.microphone}
        disabled={recording}
        onchange={(e) => set("microphone", e.currentTarget.checked)}
      />
    </label>
    <label class="row">
      <span>
        Keep each source on its own track
        <small>For editing. Discord and most players only play the first track.</small>
      </span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.separateTracks}
        disabled={recording}
        onchange={(e) => set("separateTracks", e.currentTarget.checked)}
      />
    </label>
  </section>

  <section>
    <h2>Shortcuts</h2>
    {#each hotkeyErrors as error}
      <p class="notice">{error}. Pick a different one below.</p>
    {/each}
    <div class="row">
      <span>Save replay</span>
      <HotkeyInput
        label="Save replay"
        value={settings.hotkeys.saveReplay}
        onchange={(v) => setHotkey("saveReplay", v)}
      />
    </div>
    <div class="row">
      <span>Start or stop recording</span>
      <HotkeyInput
        label="Start or stop recording"
        value={settings.hotkeys.toggleRecording}
        onchange={(v) => setHotkey("toggleRecording", v)}
      />
    </div>
    <div class="row">
      <span>Mute or unmute microphone</span>
      <HotkeyInput
        label="Mute or unmute microphone"
        value={settings.hotkeys.toggleMic}
        onchange={(v) => setHotkey("toggleMic", v)}
      />
    </div>
  </section>

  <section>
    <h2>Save to</h2>
    <form
      class="row"
      onsubmit={(e) => {
        e.preventDefault();
        if (folder.trim()) set("outputDir", folder.trim());
      }}
    >
      <input class="path" type="text" aria-label="Folder for clips and recordings" bind:value={folder} spellcheck="false" />
      <button class="plain" type="submit" disabled={folder.trim() === settings.outputDir}>Use this folder</button>
    </form>
  </section>
</div>

<style>
  .settings {
    display: flex;
    flex-direction: column;
    gap: 1.75rem;
    padding-bottom: 2rem;
  }

  h2 {
    margin-bottom: 0.25rem;
    font-size: var(--step-1);
    font-weight: 600;
  }

  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1.5rem;
    padding: 0.7rem 0;
    border-bottom: 1px solid var(--line);
  }
  .row > span:first-child {
    display: flex;
    flex-direction: column;
    max-width: 34rem;
  }
  small {
    color: var(--dim);
    font-size: var(--step--1);
  }

  .notice {
    padding: 0.6rem 0.8rem;
    border-left: 3px solid var(--amber);
    background: var(--surface);
    font-size: var(--step--1);
  }

  select,
  .path {
    padding: 0.4rem 0.6rem;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--ink);
  }
  .path {
    flex: 1;
    user-select: text;
    -webkit-user-select: text;
  }

  .choice {
    display: flex;
    border: 1px solid var(--line);
    border-radius: 6px;
    overflow: hidden;
  }
  .choice button {
    padding: 0.4rem 0.9rem;
    border: 0;
    background: transparent;
    color: var(--dim);
  }
  .choice button + button {
    border-left: 1px solid var(--line);
  }
  .choice button[aria-checked="true"] {
    background: var(--raised);
    color: var(--bone);
  }

  .plain {
    padding: 0.4rem 0.9rem;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: transparent;
  }
  .plain:disabled {
    color: var(--dim);
    cursor: default;
  }

  input[role="switch"] {
    appearance: none;
    flex: none;
    width: 2.5rem;
    height: 1.4rem;
    margin: 0;
    border-radius: 0.7rem;
    background: var(--line);
    cursor: pointer;
    position: relative;
    transition: background 120ms;
  }
  input[role="switch"]::after {
    content: "";
    position: absolute;
    top: 3px;
    left: 3px;
    width: calc(1.4rem - 6px);
    aspect-ratio: 1;
    border-radius: 50%;
    background: var(--bone);
    transition: translate 120ms;
  }
  input[role="switch"]:checked {
    background: var(--amber);
  }
  input[role="switch"]:checked::after {
    translate: 1.1rem 0;
    background: var(--ink);
  }

  :disabled {
    opacity: 0.5;
    cursor: default;
  }
</style>
