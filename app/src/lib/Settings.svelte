<script lang="ts">
  import HotkeyInput from "./HotkeyInput.svelte";
  import type { Settings } from "./api";

  interface Props {
    settings: Settings;
    hotkeyErrors: string[];
    onchange: (settings: Settings) => void;
  }
  let { settings, hotkeyErrors, onchange }: Props = $props();

  function setHotkey(key: keyof Settings["hotkeys"], value: string) {
    onchange({ ...settings, hotkeys: { ...settings.hotkeys, [key]: value } });
  }

  // Editable copy that snaps back whenever the saved folder changes.
  let folder = $derived(settings.outputDir);
</script>

<div class="panel">
  <section>
    <h2>Shortcuts</h2>
    {#each hotkeyErrors as error}
      <p class="notice">{error}</p>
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
      <span>Toggle recording</span>
      <HotkeyInput
        label="Toggle recording"
        value={settings.hotkeys.toggleRecording}
        onchange={(v) => setHotkey("toggleRecording", v)}
      />
    </div>
    <div class="row">
      <span>Toggle microphone</span>
      <HotkeyInput
        label="Toggle microphone"
        value={settings.hotkeys.toggleMic}
        onchange={(v) => setHotkey("toggleMic", v)}
      />
    </div>
  </section>

  <section>
    <h2>Output folder</h2>
    <form
      class="row"
      onsubmit={(e) => {
        e.preventDefault();
        if (folder.trim()) onchange({ ...settings, outputDir: folder.trim() });
      }}
    >
      <input class="path" type="text" aria-label="Output folder" bind:value={folder} spellcheck="false" />
      <button class="plain" type="submit" disabled={folder.trim() === settings.outputDir}>Apply</button>
    </form>
  </section>
</div>

<style>
  .path {
    flex: 1;
    padding: 0.4rem 0.6rem;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--ink);
    user-select: text;
    -webkit-user-select: text;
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
</style>
