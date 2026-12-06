<script lang="ts">
  import HotkeyInput from "./HotkeyInput.svelte";
  import { span, type Quality, type QualityInfo, type Settings } from "./api";

  interface Props {
    settings: Settings;
    quality: QualityInfo;
    recording: boolean;
    hotkeyErrors: string[];
    onchange: (settings: Settings) => void;
  }
  let { settings, quality, recording, hotkeyErrors, onchange }: Props = $props();

  const lengths = [15, 30, 60, 120, 300, 600, 1200];
  const qualities: { value: Quality; label: string; note: string }[] = [
    { value: "medium", label: "Medium", note: "Smallest files, fine for sharing." },
    { value: "high", label: "High", note: "Clean in most games." },
    { value: "ultra", label: "Ultra", note: "Closest to what you saw on screen." },
    { value: "custom", label: "Custom", note: "" },
  ];
  // Only sizes smaller than the screen; the engine never scales up.
  const resolutions = $derived([2160, 1440, 1080, 720].filter((lines) => lines < quality.screenHeight));

  // Sliders move freely and only apply when released, since applying restarts capture.
  let bitrate = $derived(settings.custom.bitrateMbps);
  let qp = $derived(settings.custom.qp);

  function setCustom(key: keyof Settings["custom"], value: number) {
    onchange({ ...settings, custom: { ...settings.custom, [key]: value } });
  }

  /** Largest file a bitrate cap allows over `seconds`, with 160 kbps of audio. */
  function megabytes(mbps: number, seconds: number): string {
    const mb = ((mbps + 0.16) * seconds) / 8;
    return mb >= 1000 ? `${(mb / 1000).toFixed(1)} GB` : `${Math.round(mb)} MB`;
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
    <label class="row">
      <span>Resolution</span>
      <select
        value={settings.resolution}
        disabled={recording}
        onchange={(e) => set("resolution", Number(e.currentTarget.value))}
      >
        <option value={0}>Same as screen ({quality.screenWidth} × {quality.screenHeight})</option>
        {#each resolutions as lines}
          <option value={lines}>{lines}p</option>
        {/each}
      </select>
    </label>
    <div class="row">
      <span>Quality</span>
      <div class="choice" role="radiogroup" aria-label="Quality">
        {#each qualities as q}
          <button
            role="radio"
            aria-checked={settings.quality === q.value}
            disabled={recording}
            onclick={() => set("quality", q.value)}
          >
            {q.label}
          </button>
        {/each}
      </div>
    </div>
    <div class="explain">
      <p>
        {#if settings.quality === "custom"}
          Your own limits, at {quality.width} × {quality.height} and {settings.fps} fps.
        {:else}
          {qualities.find((q) => q.value === settings.quality)?.note}
          {quality.width} × {quality.height} at {settings.fps} fps, up to
          <span class="numeric">{quality.mbps} Mbps</span> when a lot is moving and far less when little
          is.
        {/if}
        {#if settings.replayEnabled}
          A full replay ({span(settings.replaySeconds)}) is at most about
          <span class="numeric">{megabytes(quality.mbps, settings.replaySeconds)}</span>.
        {/if}
        An hour of recording is at most about
        <span class="numeric">{megabytes(quality.mbps, 3600)}</span>.
      </p>
      <table>
        <tbody>
          {#each qualities.slice(0, 3) as q, i}
            <tr class:current={settings.quality === q.value}>
              <th scope="row">{q.label}</th>
              <td class="numeric">up to {quality.presets[i]} Mbps</td>
              <td class="numeric">{megabytes(quality.presets[i], 60)} a minute at most</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
    {#if settings.quality === "custom"}
      <label class="row">
        <span>
          Bitrate limit
          <small>The most a busy scene may use. Higher keeps fast action cleaner.</small>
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
      <label class="row">
        <span>
          Detail in calm scenes
          <small>
            More detail makes bigger files even when little is moving. This is the encoder's QP
            floor, where lower means more detail.
          </small>
        </span>
        <span class="slider">
          <input
            type="range"
            min="10"
            max="40"
            step="1"
            value={50 - qp}
            disabled={recording}
            oninput={(e) => (qp = 50 - Number(e.currentTarget.value))}
            onchange={() => setCustom("qp", qp)}
          />
          <output class="numeric">QP {qp}</output>
        </span>
      </label>
    {/if}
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
  .row > span:first-child:not(.slider) {
    display: flex;
    flex-direction: column;
    max-width: 34rem;
  }
  small {
    color: var(--dim);
    font-size: var(--step--1);
  }

  .explain {
    padding: 0.8rem 0 0.9rem;
    border-bottom: 1px solid var(--line);
    font-size: var(--step--1);
    color: var(--dim);
  }
  .explain p {
    max-width: 38rem;
  }
  .explain .numeric {
    color: var(--bone);
  }
  table {
    margin-top: 0.7rem;
    border-collapse: collapse;
  }
  th {
    padding: 0.1rem 1.5rem 0.1rem 0;
    font-weight: 500;
    text-align: left;
  }
  td {
    padding: 0.1rem 1.5rem 0.1rem 0;
  }
  tr.current th,
  tr.current td {
    color: var(--amber);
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
