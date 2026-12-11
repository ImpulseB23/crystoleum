<script lang="ts">
  import LessIcon from "@lucide/svelte/icons/chevron-left";
  import MoreIcon from "@lucide/svelte/icons/chevron-right";
  import { listMicrophones, type AppState, type Microphone, type Settings } from "../api";

  interface Props {
    app: AppState;
    onchange: (settings: Settings) => void;
  }
  let { app, onchange }: Props = $props();

  const settings = $derived(app.settings);
  const locked = $derived(app.status.recording);

  const keep: { hours: number; label: string }[] = [
    { hours: 0, label: "Off" },
    { hours: 1, label: "1 hour" },
    { hours: 24, label: "24 hours" },
    { hours: 168, label: "7 days" },
  ];
  const kept = $derived(Math.max(0, keep.findIndex((choice) => choice.hours === settings.keepMutedHours)));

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

  function set<K extends keyof Settings>(key: K, value: Settings[K]) {
    onchange({ ...settings, [key]: value });
  }

  /** A volume ten percent up or down, on the tens. */
  const nudged = (percent: number, by: number) => Math.min(200, Math.max(0, Math.round(percent / 10) * 10 + by * 10));
</script>

{#snippet volume(key: "desktopVolume" | "micVolume")}
  {@const percent = settings[key]}
  <div class="row">
    <span class="text"><b>Volume</b></span>
    <span class="stepper">
      <button aria-label="Quieter" disabled={locked || percent <= 0} onclick={() => set(key, nudged(percent, -1))}>
        <LessIcon size="1.25rem" />
      </button>
      <output class="numeric">{percent}%</output>
      <button aria-label="Louder" disabled={locked || percent >= 200} onclick={() => set(key, nudged(percent, 1))}>
        <MoreIcon size="1.25rem" />
      </button>
    </span>
  </div>
{/snippet}

{#if locked}
  <p class="hint">Locked while recording</p>
{/if}
<label class="row">
  <span class="text"><b>Desktop audio</b></span>
  <input
    type="checkbox"
    role="switch"
    checked={settings.systemAudio}
    disabled={locked}
    onchange={(e) => set("systemAudio", e.currentTarget.checked)}
  />
</label>
{#if settings.systemAudio && settings.audioMode === "all"}
  {@render volume("desktopVolume")}
  <div class="row">
    <span class="text"><b>Keep muted audio</b></span>
    <span class="stepper">
      <button aria-label="Shorter" disabled={locked || kept === 0} onclick={() => set("keepMutedHours", keep[kept - 1].hours)}>
        <LessIcon size="1.25rem" />
      </button>
      <output>{keep[kept].label}</output>
      <button
        aria-label="Longer"
        disabled={locked || kept === keep.length - 1}
        onclick={() => set("keepMutedHours", keep[kept + 1].hours)}
      >
        <MoreIcon size="1.25rem" />
      </button>
    </span>
  </div>
{/if}
<hr />
<label class="row">
  <span class="text"><b>Microphone</b></span>
  <input
    type="checkbox"
    role="switch"
    checked={settings.microphone}
    disabled={locked}
    onchange={(e) => set("microphone", e.currentTarget.checked)}
  />
</label>
{#if settings.microphone}
  {@render volume("micVolume")}
  {#each microphones as mic (mic.id)}
    <label class="row">
      <span class="text">
        <b>{mic.name}</b>
        {#if mic.default}<small>Default</small>{/if}
      </span>
      <input
        type="checkbox"
        role="switch"
        checked={usedMics.includes(mic.id)}
        disabled={locked || (usedMics.length === 1 && usedMics[0] === mic.id)}
        onchange={() => toggleMic(mic.id)}
      />
    </label>
  {/each}
{/if}
<hr />
<label class="row">
  <span class="text">
    <b>Separate audio tracks</b>
    <small>One per app</small>
  </span>
  <input
    type="checkbox"
    role="switch"
    checked={settings.separateTracks}
    disabled={locked}
    onchange={(e) => set("separateTracks", e.currentTarget.checked)}
  />
</label>
