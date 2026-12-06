<script lang="ts">
  import HotkeyInput from "./HotkeyInput.svelte";
  import { replayLengths, span, type Quality, type QualityInfo, type Settings } from "./api";

  interface Props {
    settings: Settings;
    quality: QualityInfo;
    recording: boolean;
    hotkeyErrors: string[];
    onchange: (settings: Settings) => void;
  }
  let { settings, quality, recording, hotkeyErrors, onchange }: Props = $props();

  const choices: { value: Quality; label: string }[] = [
    { value: "low", label: "Low" },
    { value: "medium", label: "Medium" },
    { value: "high", label: "High" },
    { value: "ultra", label: "Ultra" },
    { value: "custom", label: "Custom" },
  ];
  // Only sizes smaller than the screen; recording never scales up.
  const resolutions = $derived([2160, 1440, 1080, 720].filter((lines) => lines < quality.screenHeight));

  // The slider moves freely and only applies when released, since applying restarts capture.
  let bitrate = $derived(settings.custom.bitrateMbps);

  function setCustom(key: keyof Settings["custom"], value: number) {
    onchange({ ...settings, custom: { ...settings.custom, [key]: value } });
  }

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
        <small>Changing quality or audio settings empties what's been kept so far.</small>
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
        {#each replayLengths as seconds}
          <option value={seconds}>{span(seconds)}</option>
        {/each}
      </select>
    </label>
  </section>

  <section>
    <h2>Video</h2>
    <div class="presets" role="radiogroup" aria-label="Quality">
      {#each choices as choice}
        {@const video = quality[choice.value]}
        <button
          role="radio"
          aria-checked={settings.quality === choice.value}
          disabled={recording}
          onclick={() => set("quality", choice.value)}
        >
          <span class="name">{choice.label}</span>
          <span class="spec numeric">{video.height}p, {video.fps} fps</span>
          <span class="spec numeric">{video.mbps} Mbps</span>
        </button>
      {/each}
    </div>
    {#if settings.quality === "custom"}
      <label class="row">
        <span>Resolution</span>
        <select
          value={settings.custom.resolution}
          disabled={recording}
          onchange={(e) => setCustom("resolution", Number(e.currentTarget.value))}
        >
          <option value={0}>Same as screen ({quality.screenHeight}p)</option>
          {#each resolutions as lines}
            <option value={lines}>{lines}p</option>
          {/each}
        </select>
      </label>
      <div class="row">
        <span>Frame rate</span>
        <div class="choice" role="radiogroup" aria-label="Frame rate">
          {#each [30, 60, 120] as fps}
            <button
              class="numeric"
              role="radio"
              aria-checked={settings.custom.fps === fps}
              disabled={recording}
              onclick={() => setCustom("fps", fps)}
            >
              {fps}
            </button>
          {/each}
        </div>
      </div>
      <label class="row">
        <span>
          Bitrate
          <small>Higher looks cleaner in fast action and makes bigger files.</small>
        </span>
        <span class="slider">
          <input
            type="range"
            min="2"
            max="150"
            step="1"
            value={bitrate}
            disabled={recording}
            oninput={(e) => (bitrate = Number(e.currentTarget.value))}
            onchange={() => setCustom("bitrateMbps", bitrate)}
          />
          <output class="numeric">{bitrate} Mbps</output>
        </span>
      </label>
    {/if}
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
  .row > span:first-child:not(.slider) {
    display: flex;
    flex-direction: column;
    max-width: 34rem;
  }
  small {
    color: var(--dim);
    font-size: var(--step--1);
  }

  .presets {
    display: grid;
    grid-template-columns: repeat(5, 1fr);
    gap: 0.5rem;
    padding: 0.6rem 0 0.9rem;
    border-bottom: 1px solid var(--line);
  }
  .presets button {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 0.05rem;
    padding: 0.65rem 0.6rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: transparent;
    text-align: left;
    white-space: nowrap;
    min-width: 0;
  }
  .presets button:hover:not(:disabled) {
    border-color: var(--dim);
  }
  .presets button[aria-checked="true"] {
    border-color: var(--amber);
    background: var(--surface);
  }
  .presets .name {
    font-weight: 600;
  }
  .presets .spec {
    font-size: var(--step--1);
    color: var(--dim);
  }

  .slider {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    flex: none;
  }
  .slider input {
    width: 11rem;
    accent-color: var(--amber);
  }
  .slider output {
    min-width: 5rem;
    text-align: right;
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
