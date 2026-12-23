<script lang="ts">
  import { hint } from "./hints.svelte";
  import BrowseIcon from "@lucide/svelte/icons/folder-open";
  import { getVersion } from "@tauri-apps/api/app";
  import { disable, enable, isEnabled } from "@tauri-apps/plugin-autostart";
  import { open } from "@tauri-apps/plugin-dialog";
  import HotkeyInput from "./HotkeyInput.svelte";
  import StatsSettings from "./StatsSettings.svelte";
  import { notesSince } from "./releaseNotes";
  import { checkForUpdate, installUpdate, updates } from "./updates.svelte";
  import { whatsNew } from "./whatsNew.svelte";
  import { getStreamDeckPlugin, openLogs, uninstallApp, type Action, type HotkeyError, type Settings } from "./api";

  interface Props {
    settings: Settings;
    hotkeyErrors: HotkeyError[];
    /** A recording is running: installing an update now would cut it off. */
    recording: boolean;
    onchange: (settings: Settings) => void;
    onreset: () => void;
  }
  let { settings, hotkeyErrors, recording, onchange, onreset }: Props = $props();

  let version = $state("");
  $effect(() => {
    getVersion().then((v) => (version = v));
  });
  const notes = $derived(version ? notesSince("0.0.0", version) : undefined);
  let resetting = $state(false);
  let uninstalling = $state(false);
  let uninstallError = $state("");

  const shortcuts: { action: Action; key: keyof Settings["hotkeys"]; label: string }[] = [
    { action: "toggleOverlay", key: "overlay", label: "Overlay" },
    { action: "toggleStats", key: "stats", label: "Statistics" },
    { action: "saveReplay", key: "saveReplay", label: "Save replay" },
    { action: "toggleRecording", key: "toggleRecording", label: "Toggle recording" },
    { action: "toggleMic", key: "toggleMic", label: "Mute microphone" },
    { action: "toggleDesktopAudio", key: "toggleDesktopAudio", label: "Mute desktop audio" },
    { action: "screenshot", key: "screenshot", label: "Take screenshot" },
    { action: "snip", key: "snip", label: "Snip" },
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

  async function browse(key: "outputDir" | "bufferDir") {
    const folder = await open({ directory: true, defaultPath: settings[key] });
    if (typeof folder === "string") onchange({ ...settings, [key]: folder });
  }

  function setHotkey(key: keyof Settings["hotkeys"], value: string) {
    onchange({ ...settings, hotkeys: { ...settings.hotkeys, [key]: value } });
  }
</script>

<div class="panel">
  <section>
    <h2>General</h2>
    <label class="row" {@attach hint("Opens Crystoleum in the tray when you sign in, with instant replay running.")}>
      <span>Start with Windows</span>
      <input
        type="checkbox"
        role="switch"
        checked={autostart}
        onchange={(e) => setAutostart(e.currentTarget.checked)}
      />
    </label>
    <div class="row" {@attach hint("Where clips, recordings and screenshots are saved.")}>
      <span class="stack">
        Output folder
        <small class="path">{settings.outputDir}</small>
      </span>
      <button class="plain" aria-label="Browse" {@attach hint("Browse")} onclick={() => browse("outputDir")}><BrowseIcon size={17} /></button>
    </div>
    <div class="row" {@attach hint("Where instant replay keeps the footage it's holding. It's written to the whole time, so pick a drive with free space.")}>
      <span class="stack">
        Replay buffer folder
        <small class="path">{settings.bufferDir}</small>
      </span>
      <button class="plain" aria-label="Browse" {@attach hint("Browse")} onclick={() => browse("bufferDir")}><BrowseIcon size={17} /></button>
    </div>
    <label class="row" {@attach hint("Detects games, files clips under each game, and lets you record only the game.")}>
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
      <span class="stack">
        Draw inside Vulkan games
        <small>For games that hide the overlay. Applies to games started afterwards.</small>
      </span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.vulkanOverlay}
        onchange={(e) => onchange({ ...settings, vulkanOverlay: e.currentTarget.checked })}
      />
    </label>
    <label class="row" {@attach hint("Shows a small pop-up when a replay, recording or screenshot is saved.")}>
      <span>Notifications</span>
      <input
        type="checkbox"
        role="switch"
        checked={settings.notifications}
        onchange={(e) => onchange({ ...settings, notifications: e.currentTarget.checked })}
      />
    </label>
    {#if settings.notifications}
      <label class="row">
        <span>Notification position</span>
        <select
          value={settings.notificationPosition}
          onchange={(e) =>
            onchange({ ...settings, notificationPosition: e.currentTarget.value as Settings["notificationPosition"] })}
        >
          <option value="topLeft">Top left</option>
          <option value="topRight">Top right</option>
          <option value="bottomLeft">Bottom left</option>
          <option value="bottomRight">Bottom right</option>
        </select>
      </label>
    {/if}
    <label class="row" {@attach hint("Caps how much space saved clips may use. When it's reached, the oldest clips are deleted first. Favourites are kept.")}>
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

  <StatsSettings stats={settings.stats} games={settings.gameFeatures} onchange={(stats) => onchange({ ...settings, stats })} />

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
    <div class="row" {@attach hint("Adds Crystoleum buttons to an Elgato Stream Deck.")}>
      <span>Stream Deck plugin</span>
      <button class="plain" onclick={() => getStreamDeckPlugin()}>Download</button>
    </div>
  </section>

  <section>
    <h2>About</h2>
    <div class="row">
      <span>Version</span>
      <span class="numeric fact">{version}</span>
    </div>
    <div class="row">
      <span class="stack">
        Updates
        {#if updates.status === "ready"}
          <small class="numeric">{updates.version} downloaded</small>
        {:else if updates.status === "downloading"}
          <small class="numeric">Downloading {updates.version}, {Math.round(updates.progress * 100)}%</small>
        {:else if updates.status === "installing"}
          <small class="numeric">Installing {updates.version}</small>
        {:else if updates.status === "none"}
          <small>Up to date</small>
        {:else if updates.status === "error"}
          <small class="problem">{updates.error}</small>
        {/if}
      </span>
      {#if updates.status === "ready"}
        <button class="plain" disabled={recording} {@attach hint(recording ? "Stop the recording first" : undefined)} onclick={installUpdate}>
          Restart to update
        </button>
      {:else}
        <button class="plain" disabled={updates.status === "checking" || updates.status === "downloading" || updates.status === "installing"} onclick={checkForUpdate}>
          Check for updates
        </button>
      {/if}
    </div>
    {#if notes}
      <div class="row">
        <span>What's new</span>
        <button class="plain" onclick={() => (whatsNew.note = notes)}>Show</button>
      </div>
    {/if}
    <div class="row">
      <span>Tour</span>
      <button class="plain" onclick={() => onchange({ ...settings, toured: false })}>Show</button>
    </div>
    <div class="row">
      <span>Logs</span>
      <button class="plain" onclick={() => openLogs()}>Show</button>
    </div>
    <div class="row">
      <span>License</span>
      <span class="fact">GPL-3.0-or-later</span>
    </div>
    <div class="row">
      <span>Reset settings</span>
      {#if resetting}
        <span class="confirm">
          <button class="plain" onclick={() => (resetting = false)}>Cancel</button>
          <button
            class="plain danger"
            onclick={() => {
              resetting = false;
              onreset();
            }}
          >
            Reset
          </button>
        </span>
      {:else}
        <button class="plain" onclick={() => (resetting = true)}>Reset</button>
      {/if}
    </div>
    <div class="row">
      <span class="stack">
        Uninstall
        {#if uninstallError}
          <small class="problem">{uninstallError}</small>
        {/if}
      </span>
      {#if uninstalling}
        <span class="confirm">
          <button class="plain" onclick={() => (uninstalling = false)}>Cancel</button>
          <button
            class="plain danger"
            onclick={() => {
              uninstalling = false;
              uninstallApp().catch((error) => (uninstallError = String(error)));
            }}
          >
            Uninstall
          </button>
        </span>
      {:else}
        <button
          class="plain"
          disabled={recording}
          {@attach hint(recording ? "Stop the recording first" : "Opens the Windows uninstaller and closes Crystoleum")}
          onclick={() => (uninstalling = true)}
        >
          Uninstall
        </button>
      {/if}
    </div>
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
  .fact {
    color: var(--dim);
    user-select: text;
    -webkit-user-select: text;
  }
  .confirm {
    display: flex;
    gap: 0.5rem;
  }
  .danger {
    border-color: var(--coral);
    color: var(--coral);
  }
</style>
