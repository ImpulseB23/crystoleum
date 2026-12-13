<script lang="ts">
  import { hint } from "./hints.svelte";
  import RemoveIcon from "@lucide/svelte/icons/x";
  import Knob from "./Knob.svelte";
  import {
    listAudioPrograms,
    listCodecs,
    listTenBitCodecs,
    listMicrophones,
    listSources,
    bitrates,
    megabytes,
    span,
    type Codec,
    type Microphone,
    type Output,
    type Settings,
    type Source,
    type Sources,
  } from "./api";

  interface Props {
    settings: Settings;
    output: Output;
    /** Bytes a second capture is producing right now, once that can be told. */
    rate: number | null;
    recording: boolean;
    onchange: (settings: Settings) => void;
  }
  let { settings, output, rate, recording, onchange }: Props = $props();

  // Only sizes smaller than the screen; recording never scales up. 0 is the screen's own size.
  const resolutions = $derived([...[480, 720, 1080, 1440, 2160].filter((lines) => lines < output.screenHeight), 0]);
  /** Bitrate under the pointer while its knob turns, so the sizes follow before it's applied. */
  let turning = $state<number | null>(null);
  const mbps = $derived(turning ?? output.video.mbps);

  let sources = $state<Sources>({ monitors: [], windows: [] });
  // Until the list has loaded, the current screen stands in so the picker isn't empty.
  const monitorChoices = $derived(
    sources.monitors.length
      ? sources.monitors
      : [{ index: 0, name: "Screen", width: output.screenWidth, height: output.screenHeight, primary: true }],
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

</script>

<div class="panel">
  {#if recording}
    <p class="notice">Locked while recording.</p>
  {/if}

  <section>
    <h2>Source</h2>
    <label class="row" {@attach hint("What gets recorded: one screen, one window, or only games while they run.")}>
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
    <label class="row" {@attach hint("Keeps the most recent moments in a buffer the whole time, so something can be saved after it happened.")}>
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
    <div class="knobs">
      <Knob
        label="Resolution"
        help="The height of the recorded picture. Native matches your screen. Lower values make smaller files."
        stops={resolutions}
        value={settings.resolution}
        format={(lines) => `${lines || output.screenHeight}p`}
        detail={(lines) => (lines === 0 ? "Native" : "")}
        disabled={recording}
        onchange={(lines) => set("resolution", lines)}
      />
      <Knob
        label="Frame rate"
        help="Frames recorded per second. Higher looks smoother in motion and makes larger files."
        stops={[30, 60, 120]}
        value={settings.fps}
        format={String}
        detail={() => "fps"}
        disabled={recording}
        onchange={(fps) => set("fps", fps)}
      />
      <div class="bitrate">
        <Knob
          label="Bitrate"
          help="The most data a second of video may use. Higher keeps more detail in fast scenes. Auto picks a limit for your resolution and frame rate."
          stops={bitrates}
          value={output.video.mbps}
          mark={output.video.recommended}
          format={String}
          detail={() => "Mbps"}
          disabled={recording}
          oninput={(value) => (turning = value)}
          onchange={(value) => set("bitrateMbps", value)}
        />
        <button
          class="auto"
          aria-pressed={settings.bitrateMbps === 0}
          disabled={recording}
          onclick={() => set("bitrateMbps", 0)}
        >
          Auto
        </button>
      </div>
    </div>
    <dl class="sizes">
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
      {#if rate !== null}
        <div>
          <dt>Now</dt>
          <dd class="numeric">{Math.round((rate * 8) / 1e6)} Mbps</dd>
        </div>
      {/if}
    </dl>
    <label class="row" {@attach hint("How the video is compressed. H.264 plays everywhere. HEVC and AV1 give the same picture in a smaller file, but older devices and some apps can't play them.")}>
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
      <label class="row" {@attach hint("Records more shades of each colour, which smooths gradients like skies and smoke. Some players and editors can't open 10-bit files.")}>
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
  </section>

  <section>
    <h2>Video</h2>
    <label class="row" {@attach hint("Games played stretched, such as 4:3, are recorded stretched to fill the frame, with no black bars.")}>
      <span>Stretched resolution</span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.stretch}
        disabled={recording}
        onchange={(e) => set("stretch", e.currentTarget.checked)}
      />
    </label>
    <label class="row" {@attach hint("Shows the mouse pointer in recordings.")}>
      <span>Cursor</span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.cursor}
        disabled={recording}
        onchange={(e) => set("cursor", e.currentTarget.checked)}
      />
    </label>
    <label class="row" {@attach hint("Leaves out frames where the picture didn't change. Files get smaller, but the frame rate is no longer constant, which editing software handles poorly.")}>
      <span>Skip duplicate frames</span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.skipStill}
        disabled={recording}
        onchange={(e) => set("skipStill", e.currentTarget.checked)}
      />
    </label>
  </section>

  <section>
    <h2>Audio</h2>
    <label class="row" {@attach hint("Records the sound your PC plays.")}>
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
      <div class="row device" {@attach hint("Everything records all sound the PC plays. Chosen apps records only the apps you pick.")}>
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
        <label class="row device" {@attach hint("While desktop audio is muted, the sound is still kept with the clip for this long and can be brought back from the clip's menu. After that it's deleted.")}>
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
        <div class="row device" {@attach hint("Apps whose sound is left out of recordings.")}>
          <span>Muted apps</span>
          <span class="blocked">
            {#each settings.audioBlocked as exe (exe)}
              <button
                class="chip"
                disabled={recording}
                {@attach hint(`Unmute ${appName(exe)}`)}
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
    <label class="row" {@attach hint("Records your microphone along with the video.")}>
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
      <label class="row device" {@attach hint("Removes sound from your speakers that the microphone picks up.")}>
        <span>Echo cancellation</span>
        <input
          type="checkbox"
          role="switch"
          checked={settings.micEcho}
          disabled={recording}
          onchange={(e) => set("micEcho", e.currentTarget.checked)}
        />
      </label>
      <label class="row device" {@attach hint("Removes steady background noise such as fans and hum.")}>
        <span>Noise suppression</span>
        <input
          type="checkbox"
          role="switch"
          checked={settings.micSuppression}
          disabled={recording}
          onchange={(e) => set("micSuppression", e.currentTarget.checked)}
        />
      </label>
      <label class="row device" {@attach hint("Evens out your voice: quiet speech is raised and loud moments are held back.")}>
        <span>Compressor</span>
        <input
          type="checkbox"
          role="switch"
          checked={settings.micCompressor}
          disabled={recording}
          onchange={(e) => set("micCompressor", e.currentTarget.checked)}
        />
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
    <label class="row" {@attach hint("Saves each app and the microphone as its own track, so each can be muted, trimmed or mixed after recording.")}>
      <span>Separate audio tracks <small>One per app</small></span>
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
  /* The ticks that pick devices. A switch in one of these rows keeps its own shape. */
  .device input[type="checkbox"]:not([role="switch"]) {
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
  .knobs {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    align-items: start;
    gap: 0.5rem;
    padding: 0.6rem 0 0.9rem;
  }
  .bitrate {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.35rem;
    min-width: 0;
  }
  .auto {
    padding: 0.1rem 0.6rem;
    border: 1px solid var(--line);
    border-radius: 999px;
    background: transparent;
    font-size: var(--step--1);
    color: var(--dim);
  }
  .auto:hover:not(:disabled) {
    border-color: var(--dim);
  }
  .auto[aria-pressed="true"] {
    border-color: var(--amber);
    color: var(--bone);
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

</style>
