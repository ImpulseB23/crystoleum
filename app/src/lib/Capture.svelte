<script lang="ts">
  import RemoveIcon from "@lucide/svelte/icons/x";
  import {
    listAudioPrograms,
    listCodecs,
    listTenBitCodecs,
    listMicrophones,
    listSources,
    fileSize,
    megabytes,
    span,
    type Codec,
    type Microphone,
    type Quality,
    type QualityInfo,
    type Settings,
    type Source,
    type Sources,
  } from "./api";

  interface Props {
    settings: Settings;
    quality: QualityInfo;
    /** Bytes a second capture is producing right now, once that can be told. */
    rate: number | null;
    recording: boolean;
    onchange: (settings: Settings) => void;
  }
  let { settings, quality, rate, recording, onchange }: Props = $props();

  const choices: { value: Quality; label: string }[] = [
    { value: "low", label: "Low" },
    { value: "medium", label: "Medium" },
    { value: "high", label: "High" },
    { value: "ultra", label: "Ultra" },
    { value: "custom", label: "Custom" },
  ];
  // Only sizes smaller than the screen; recording never scales up.
  const resolutions = $derived([2160, 1440, 1080, 720, 480].filter((lines) => lines < quality.screenHeight));

  // The slider moves freely and only applies when released, since applying restarts capture.
  let bitrate = $derived(settings.custom.bitrateMbps);

  let sources = $state<Sources>({ monitors: [], windows: [] });
  // Until the list has loaded, the current screen stands in so the picker isn't empty.
  const monitorChoices = $derived(
    sources.monitors.length
      ? sources.monitors
      : [{ index: 0, name: "Screen", width: quality.screenWidth, height: quality.screenHeight, primary: true }],
  );
  const refresh = () => listSources().then((list) => (sources = list));
  $effect(() => void refresh());

  const codecNames: Record<Codec, string> = { h264: "H.264", hevc: "HEVC", av1: "AV1" };
  let codecs = $state<Codec[]>(["h264"]);
  $effect(() => {
    listCodecs().then((list) => (codecs = list));
  });
  let tenBitCodecs = $state<Codec[]>([]);
  $effect(() => {
    listTenBitCodecs().then((list) => (tenBitCodecs = list));
  });

  // Programs that can be recorded one by one: those with sound now, and those already chosen.
  let playing = $state<string[]>([]);
  const loadPrograms = () => listAudioPrograms().then((list) => (playing = list), () => {});
  $effect(() => {
    if (settings.systemAudio) loadPrograms();
  });
  const programs = $derived(
    [...new Set([...settings.audioApps.map((app) => app.exe), ...playing])].sort((a, b) => a.localeCompare(b)),
  );
  const chosen = (exe: string) => settings.audioApps.find((app) => app.exe === exe);

  // Apps people most often want left out, offered whether or not they're running.
  const callApps = ["Discord.exe", "Zoom.exe", "ms-teams.exe"];
  const blockable = $derived(
    [...new Set([...callApps, ...playing])]
      .filter((exe) => !settings.audioBlocked.some((blocked) => blocked.toLowerCase() === exe.toLowerCase()))
      .sort((a, b) => a.localeCompare(b)),
  );
  const appName = (exe: string) => exe.replace(/.exe$/i, "");

  function toggleProgram(exe: string) {
    const audioApps = chosen(exe)
      ? settings.audioApps.filter((app) => app.exe !== exe)
      : [...settings.audioApps, { exe, volume: 100 }];
    set("audioApps", audioApps);
  }

  function programVolume(exe: string, volume: number) {
    set("audioApps", settings.audioApps.map((app) => (app.exe === exe ? { ...app, volume } : app)));
  }

  let microphones = $state<Microphone[]>([]);
  $effect(() => {
    if (settings.microphone) listMicrophones().then((list) => (microphones = list), () => {});
  });
  const defaultMic = $derived(microphones.find((m) => m.default)?.id);
  // No saved choice means the default device.
  const usedMics = $derived(settings.microphones.length ? settings.microphones : defaultMic ? [defaultMic] : []);

  function toggleMic(id: string) {
    const next = usedMics.includes(id) ? usedMics.filter((m) => m !== id) : [...usedMics, id];
    if (next.length === 0) return;
    // With only the default one picked, keep following whatever the default is.
    set("microphones", next.length === 1 && next[0] === defaultMic ? [] : next);
  }

  function sourceKey(source: Source) {
    if (source.kind === "games") return "games";
    return source.kind === "screen" ? `screen:${source.monitor}` : `window:${source.exe}`;
  }

  // One entry per program, plus the saved one even if it isn't open right now.
  const windowChoices = $derived.by(() => {
    const seen = new Map<string, { exe: string; title: string }>();
    if (settings.source.kind === "window") seen.set(settings.source.exe.toLowerCase(), settings.source);
    for (const w of sources.windows) if (!seen.has(w.exe.toLowerCase())) seen.set(w.exe.toLowerCase(), w);
    return [...seen.values()];
  });

  function pickSource(key: string) {
    if (key === "games") return set("source", { kind: "games" });
    const [kind, value] = [key.slice(0, key.indexOf(":")), key.slice(key.indexOf(":") + 1)];
    if (kind === "screen") return set("source", { kind: "screen", monitor: Number(value) });
    const choice = windowChoices.find((w) => w.exe === value);
    if (choice) set("source", { kind: "window", exe: choice.exe, title: choice.title });
  }

  function set<K extends keyof Settings>(key: K, value: Settings[K]) {
    onchange({ ...settings, [key]: value });
  }

  function setCustom(key: keyof Settings["custom"], value: number) {
    onchange({ ...settings, custom: { ...settings.custom, [key]: value } });
  }
</script>

<div class="panel">
  {#if recording}
    <p class="notice">Locked while recording.</p>
  {/if}

  <section>
    <h2>Source</h2>
    <label class="row">
      <span class="stack">
        Capture
        {#if settings.source.kind === "window"}<small>Only this window and its audio</small>{/if}
        {#if settings.source.kind === "games"}<small>Only the game, while it's running</small>{/if}
      </span>
      <select value={sourceKey(settings.source)} disabled={recording} onfocus={refresh} onchange={(e) => pickSource(e.currentTarget.value)}>
        <option value="games">Games</option>
        <optgroup label="Screens">
          {#each monitorChoices as monitor}
            <option value={"screen:" + monitor.index}>
              {monitor.name} ({monitor.width} × {monitor.height})
            </option>
          {/each}
        </optgroup>
        <optgroup label="Windows">
          {#each windowChoices as choice}
            <option value={"window:" + choice.exe}>{choice.title} ({choice.exe})</option>
          {/each}
        </optgroup>
      </select>
    </label>
  </section>

  <section>
    <h2>Instant replay</h2>
    <label class="row">
      <span>Enabled</span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.replayEnabled}
        disabled={recording}
        onchange={(e) => set("replayEnabled", e.currentTarget.checked)}
      />
    </label>
  </section>

  <section>
    <h2>Quality</h2>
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
          <span class="spec numeric">{video.height}p</span>
          <span class="spec numeric">{video.fps} fps</span>
        </button>
      {/each}
    </div>
    <label class="row">
      <span class="stack">
        Codec
        {#if settings.codec !== "h264"}<small>Smaller files</small>{/if}
      </span>
      <select value={settings.codec} disabled={recording} onchange={(e) => set("codec", e.currentTarget.value as Codec)}>
        {#each codecs as codec}
          <option value={codec}>{codecNames[codec]}</option>
        {/each}
      </select>
    </label>
    {#if tenBitCodecs.includes(settings.codec)}
      <label class="row">
        <span>10-bit color</span>
        <input
          type="checkbox"
          role="switch"
          checked={settings.tenBit}
          disabled={recording}
          onchange={(e) => set("tenBit", e.currentTarget.checked)}
        />
      </label>
    {/if}
    {#if settings.quality === "custom"}
      <label class="row">
        <span>Resolution</span>
        <select
          value={settings.custom.resolution}
          disabled={recording}
          onchange={(e) => setCustom("resolution", Number(e.currentTarget.value))}
        >
          <option value={0}>Native ({quality.screenHeight}p)</option>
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
        <span>Bitrate</span>
        <span class="slider">
          <input
            type="range"
            min="1"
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
    {#if quality.current.mbps !== null}
      {@const mbps = quality.current.mbps}
      <dl class="sizes">
        <div>
          <dt>Bitrate</dt>
          <dd class="numeric">{mbps} Mbps max</dd>
        </div>
        <div>
          <dt>1 minute</dt>
          <dd class="numeric">{megabytes(mbps, 60)} max</dd>
        </div>
        {#if settings.replayEnabled}
          <div>
            <dt>Replay ({span(settings.replaySeconds)})</dt>
            <dd class="numeric">{megabytes(mbps, settings.replaySeconds)} max</dd>
          </div>
        {/if}
      </dl>
    {:else if rate !== null}
      <dl class="sizes">
        <div>
          <dt>Bitrate now</dt>
          <dd class="numeric">{Math.round((rate * 8) / 1e6)} Mbps</dd>
        </div>
        <div>
          <dt>1 minute</dt>
          <dd class="numeric">{fileSize(rate * 60)}</dd>
        </div>
        {#if settings.replayEnabled}
          <div>
            <dt>Replay ({span(settings.replaySeconds)})</dt>
            <dd class="numeric">{fileSize(rate * settings.replaySeconds)}</dd>
          </div>
        {/if}
      </dl>
    {/if}
  </section>

  <section>
    <h2>Video</h2>
    <label class="row">
      <span class="stack">
        Stretched resolution
        <small>4:3 and other stretched games fill the frame, no black bars</small>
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
      <span>Cursor</span>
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
      <span>Desktop audio</span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.systemAudio}
        disabled={recording}
        onchange={(e) => set("systemAudio", e.currentTarget.checked)}
      />
    </label>
    {#if settings.systemAudio && settings.source.kind !== "window"}
      <div class="row device">
        <span>Record</span>
        <div class="choice" role="radiogroup" aria-label="Desktop audio from">
          <button role="radio" aria-checked={settings.audioMode === "all"} disabled={recording} onclick={() => set("audioMode", "all")}>
            Everything
          </button>
          <button role="radio" aria-checked={settings.audioMode === "apps"} disabled={recording} onclick={() => set("audioMode", "apps")}>
            Chosen apps
          </button>
        </div>
      </div>
      {#if settings.audioMode === "all"}
        <label class="row device">
          <span>Volume</span>
          <span class="volume">
            <input type="range" min="0" max="200" step="5" value={settings.desktopVolume} disabled={recording} onchange={(e) => set("desktopVolume", Number(e.currentTarget.value))} />
            <span class="numeric">{settings.desktopVolume}%</span>
          </span>
        </label>
        <label class="row device">
          <span>Keep muted audio</span>
          <select
            value={settings.keepMutedHours}
            disabled={recording}
            onchange={(e) => set("keepMutedHours", Number(e.currentTarget.value))}
          >
            <option value={0}>Off</option>
            <option value={1}>1 hour</option>
            <option value={24}>24 hours</option>
            <option value={168}>7 days</option>
          </select>
        </label>
        <div class="row device">
          <span>Muted apps</span>
          <span class="blocked">
            {#each settings.audioBlocked as exe (exe)}
              <button
                class="chip"
                disabled={recording}
                title="Unmute {appName(exe)}"
                onclick={() => set("audioBlocked", settings.audioBlocked.filter((blocked) => blocked !== exe))}
              >
                {appName(exe)}<RemoveIcon size={13} />
              </button>
            {/each}
            <select
              aria-label="Mute an app"
              value=""
              disabled={recording}
              onfocus={loadPrograms}
              onchange={(e) => {
                if (e.currentTarget.value) set("audioBlocked", [...settings.audioBlocked, e.currentTarget.value]);
                e.currentTarget.value = "";
              }}
            >
              <option value="">Mute app</option>
              {#each blockable as exe (exe)}
                <option value={exe}>{appName(exe)}</option>
              {/each}
            </select>
          </span>
        </div>
      {:else}
        {#each programs as exe (exe)}
          {@const app = chosen(exe)}
          <div class="row device">
            <label class="program">
              <input type="checkbox" checked={!!app} disabled={recording} onchange={() => toggleProgram(exe)} />
              {exe.replace(/.exe$/i, "")}
            </label>
            {#if app}
              <span class="volume">
                <input type="range" min="0" max="200" step="5" value={app.volume} aria-label="{exe} volume" disabled={recording} onchange={(e) => programVolume(exe, Number(e.currentTarget.value))} />
                <span class="numeric">{app.volume}%</span>
              </span>
            {/if}
          </div>
        {/each}
      {/if}
    {/if}
    <label class="row">
      <span>Microphone</span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.microphone}
        disabled={recording}
        onchange={(e) => set("microphone", e.currentTarget.checked)}
      />
    </label>
    {#if settings.microphone}
      <label class="row device">
        <span>Volume</span>
        <span class="volume">
          <input type="range" min="0" max="200" step="5" value={settings.micVolume} disabled={recording} onchange={(e) => set("micVolume", Number(e.currentTarget.value))} />
          <span class="numeric">{settings.micVolume}%</span>
        </span>
      </label>
      {#each microphones as mic (mic.id)}
        <label class="row device">
          <span>{mic.name}{#if mic.default}<small>Default</small>{/if}</span>
          <input
            type="checkbox"
            checked={usedMics.includes(mic.id)}
            disabled={recording || (usedMics.length === 1 && usedMics[0] === mic.id)}
            onchange={() => toggleMic(mic.id)}
          />
        </label>
      {/each}
    {/if}
    <label class="row">
      <span>Separate audio tracks <small>For editing</small></span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.separateTracks}
        disabled={recording}
        onchange={(e) => set("separateTracks", e.currentTarget.checked)}
      />
    </label>
  </section>
</div>

<style>
  select {
    max-width: 22rem;
  }
  .device {
    padding-left: 1.25rem;
    font-size: var(--step--1);
  }
  .device input[type="checkbox"] {
    width: 1rem;
    height: 1rem;
    accent-color: var(--amber);
  }
  .program {
    display: flex;
    align-items: center;
    gap: 0.6rem;
  }
  .volume {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    color: var(--dim);
  }
  .blocked {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    align-items: center;
    gap: 0.4rem;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 0.3rem;
    padding: 0.25rem 0.55rem;
    border: 1px solid var(--line);
    border-radius: 999px;
    background: var(--raised);
    font-size: var(--step--1);
  }
  .chip:hover:not(:disabled) {
    border-color: var(--coral);
  }
  .blocked select {
    min-height: 0;
    padding: 0.25rem 0.6rem;
    font-size: var(--step--1);
  }
  .volume input {
    width: 9rem;
    accent-color: var(--amber);
  }
  .volume span {
    width: 2.8rem;
    text-align: right;
  }
  .presets {
    display: grid;
    grid-template-columns: repeat(5, 1fr);
    gap: 0.5rem;
    padding: 0.6rem 0 0.9rem;
  }
  .presets button {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 0.05rem;
    min-width: 0;
    padding: 0.65rem 0.6rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: transparent;
    text-align: left;
    white-space: nowrap;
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

  .sizes {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 0.5rem;
    margin: 0;
    padding: 0.9rem 0;
    border-top: 1px solid var(--line);
    border-bottom: 1px solid var(--line);
  }
  .sizes dt {
    font-size: var(--step--1);
    color: var(--dim);
  }
  .sizes dd {
    margin: 0;
    font-size: var(--step-1);
    font-weight: 600;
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
</style>
