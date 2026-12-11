<script lang="ts">
  import LessIcon from "@lucide/svelte/icons/chevron-left";
  import MoreIcon from "@lucide/svelte/icons/chevron-right";
  import { bitrates, listCodecs, listTenBitCodecs, megabytes, span, type AppState, type Codec, type Settings } from "../api";

  interface Props {
    app: AppState;
    onchange: (settings: Settings) => void;
  }
  let { app, onchange }: Props = $props();

  const settings = $derived(app.settings);
  const video = $derived(app.output.video);
  const locked = $derived(app.status.recording);

  // Only sizes smaller than the screen; recording never scales up. 0 is the screen's own size.
  const resolutions = $derived([
    ...[480, 720, 1080, 1440, 2160].filter((lines) => lines < app.output.screenHeight),
    0,
  ]);
  const rates = [30, 60, 120];

  const codecNames: Record<Codec, string> = { h264: "H.264", hevc: "HEVC", av1: "AV1" };
  let codecs = $state<Codec[]>(["h264"]);
  let tenBitCodecs = $state<Codec[]>([]);
  $effect(() => {
    listCodecs().then((list) => (codecs = list));
    listTenBitCodecs().then((list) => (tenBitCodecs = list));
  });

  /** The stop closest to the bitrate in use, which may sit between two of them. */
  const bitrate = $derived(
    bitrates.reduce((best, stop) => (Math.abs(stop - video.mbps) < Math.abs(best - video.mbps) ? stop : best)),
  );

  function set<K extends keyof Settings>(key: K, value: Settings[K]) {
    onchange({ ...settings, [key]: value });
  }

  /** The value `by` places along `list` from `current`, or `current` at either end. */
  function next<T>(list: readonly T[], current: T, by: number): T {
    return list[Math.max(0, list.indexOf(current)) + by] ?? current;
  }
</script>

{#snippet stepper<T>(list: readonly T[], current: T, text: string, pick: (value: T) => void)}
  <span class="stepper">
    <button aria-label="Previous" disabled={locked || next(list, current, -1) === current} onclick={() => pick(next(list, current, -1))}>
      <LessIcon size="1.25rem" />
    </button>
    <output class="numeric">{text}</output>
    <button aria-label="Next" disabled={locked || next(list, current, 1) === current} onclick={() => pick(next(list, current, 1))}>
      <MoreIcon size="1.25rem" />
    </button>
  </span>
{/snippet}

{#if locked}
  <p class="hint">Locked while recording</p>
{/if}
<div class="row">
  <span class="text"><b>Resolution</b></span>
  {@render stepper(resolutions, settings.resolution, `${settings.resolution || app.output.screenHeight}p`, (lines) =>
    set("resolution", lines),
  )}
</div>
<div class="row">
  <span class="text"><b>Frame rate</b></span>
  {@render stepper(rates, settings.fps, `${settings.fps} fps`, (fps) => set("fps", fps))}
</div>
<div class="row">
  <span class="text"><b>Codec</b></span>
  {@render stepper(codecs, settings.codec, codecNames[settings.codec], (codec) => set("codec", codec))}
</div>
{#if tenBitCodecs.includes(settings.codec)}
  <label class="row">
    <span class="text"><b>10-bit color</b></span>
    <input
      type="checkbox"
      role="switch"
      checked={settings.tenBit}
      disabled={locked}
      onchange={(e) => set("tenBit", e.currentTarget.checked)}
    />
  </label>
{/if}
<hr />
<label class="row">
  <span class="text"><b>Auto bitrate</b></span>
  <input
    type="checkbox"
    role="switch"
    checked={settings.bitrateMbps === 0}
    disabled={locked}
    onchange={(e) => set("bitrateMbps", e.currentTarget.checked ? 0 : video.mbps)}
  />
</label>
<div class="row">
  <span class="text"><b>Bitrate</b></span>
  {@render stepper(bitrates, bitrate, `${video.mbps} Mbps`, (mbps) => set("bitrateMbps", mbps))}
</div>
<dl class="facts">
  <div>
    <dt>1 minute</dt>
    <dd class="numeric">{megabytes(video.mbps, 60)} max</dd>
  </div>
  {#if settings.replayEnabled}
    <div>
      <dt>Replay ({span(settings.replaySeconds)})</dt>
      <dd class="numeric">{megabytes(video.mbps, settings.replaySeconds)} max</dd>
    </div>
  {/if}
</dl>
<hr />
<label class="row">
  <span class="text">
    <b>Stretched resolution</b>
    <small>4:3 and other stretched games fill the frame, no black bars</small>
  </span>
  <input
    type="checkbox"
    role="switch"
    checked={settings.stretch}
    disabled={locked}
    onchange={(e) => set("stretch", e.currentTarget.checked)}
  />
</label>
<label class="row">
  <span class="text"><b>Cursor</b></span>
  <input
    type="checkbox"
    role="switch"
    checked={settings.cursor}
    disabled={locked}
    onchange={(e) => set("cursor", e.currentTarget.checked)}
  />
</label>
