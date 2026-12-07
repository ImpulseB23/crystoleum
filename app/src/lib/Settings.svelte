<script lang="ts">
  import BrowseIcon from "@lucide/svelte/icons/folder-open";
  import { disable, enable, isEnabled } from "@tauri-apps/plugin-autostart";
  import { open } from "@tauri-apps/plugin-dialog";
  import HotkeyInput from "./HotkeyInput.svelte";
  import type { Action, HotkeyError, Settings } from "./api";

  interface Props {
    settings: Settings;
    hotkeyErrors: HotkeyError[];
    onchange: (settings: Settings) => void;
  }
  let { settings, hotkeyErrors, onchange }: Props = $props();

  const shortcuts: { action: Action; key: keyof Settings["hotkeys"]; label: string }[] = [
    { action: "saveReplay", key: "saveReplay", label: "Save replay" },
    { action: "toggleRecording", key: "toggleRecording", label: "Toggle recording" },
    { action: "toggleMic", key: "toggleMic", label: "Mute microphone" },
    { action: "toggleDesktopAudio", key: "toggleDesktopAudio", label: "Mute desktop audio" },
    { action: "screenshot", key: "screenshot", label: "Take screenshot" },
    { action: "bookmark", key: "bookmark", label: "Bookmark while recording" },
    { action: "togglePause", key: "pause", label: "Pause recording" },
  ];

  let autostart = $state(false);
  $effect(() => {
    isEnabled().then((enabled) => (autostart = enabled));
  });

  async function setAutostart(enabled: boolean) {
    await (enabled ? enable() : disable());
    autostart = await isEnabled();
  }

  async function browse() {
    const folder = await open({ directory: true, defaultPath: settings.outputDir });
    if (typeof folder === "string") onchange({ ...settings, outputDir: folder });
  }

  function setHotkey(key: keyof Settings["hotkeys"], value: string) {
    onchange({ ...settings, hotkeys: { ...settings.hotkeys, [key]: value } });
  }
</script>

<div class="panel">
  <section>
    <h2>General</h2>
    <label class="row">
      <span>Start with Windows</span>
      <input
        type="checkbox"
        role="switch"
        checked={autostart}
        onchange={(e) => setAutostart(e.currentTarget.checked)}
      />
    </label>
    <div class="row">
      <span class="stack">
        Output folder
        <small class="path">{settings.outputDir}</small>
      </span>
      <button class="plain" aria-label="Browse" title="Browse" onclick={browse}><BrowseIcon size={17} /></button>
    </div>
    <label class="row">
      <span>Game features</span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.gameFeatures}
        onchange={(e) => {
          const gameFeatures = e.currentTarget.checked;
          const source = !gameFeatures && settings.source.kind === "games" ? { kind: "screen" as const, monitor: 0 } : settings.source;
          onchange({ ...settings, gameFeatures, source });
        }}
      />
    </label>
    <label class="row">
      <span>Notifications</span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.notifications}
        onchange={(e) => onchange({ ...settings, notifications: e.currentTarget.checked })}
      />
    </label>
    <label class="row">
      <span class="stack">
        Storage limit
        {#if settings.storageLimitGb}<small>Oldest clips are deleted first. Favourites are kept.</small>{/if}
      </span>
      <select
        value={settings.storageLimitGb}
        onchange={(e) => onchange({ ...settings, storageLimitGb: Number(e.currentTarget.value) })}
      >
        <option value={0}>Off</option>
        {#each [10, 25, 50, 100, 250, 500] as gb}
          <option value={gb}>{gb} GB</option>
        {/each}
      </select>
    </label>
  </section>

  <section>
    <h2>Shortcuts</h2>
    {#each shortcuts as shortcut}
      {@const error = hotkeyErrors.find((e) => e.action === shortcut.action)}
      <div class="row">
        <span class="stack">
          {shortcut.label}
          {#if error}<small class="problem">{error.message}</small>{/if}
        </span>
        <HotkeyInput
          label={shortcut.label}
          value={settings.hotkeys[shortcut.key]}
          onchange={(v) => setHotkey(shortcut.key, v)}
        />
      </div>
    {/each}
  </section>
</div>

<style>
  .path {
    overflow-wrap: anywhere;
    user-select: text;
    -webkit-user-select: text;
  }
  .problem {
    color: var(--coral);
  }
  .plain {
    flex: none;
    padding: 0.4rem 0.9rem;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: transparent;
  }
  .plain:hover {
    border-color: var(--dim);
  }
</style>
