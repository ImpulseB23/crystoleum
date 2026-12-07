<script lang="ts">
  import { onMount } from "svelte";
  import CameraIcon from "@lucide/svelte/icons/camera";
  import GamepadIcon from "@lucide/svelte/icons/gamepad-2";
  import OpenIcon from "@lucide/svelte/icons/app-window";
  import MicIcon from "@lucide/svelte/icons/mic";
  import MicOffIcon from "@lucide/svelte/icons/mic-off";
  import MonitorIcon from "@lucide/svelte/icons/monitor";
  import PauseIcon from "@lucide/svelte/icons/pause";
  import PlayIcon from "@lucide/svelte/icons/play";
  import SaveIcon from "@lucide/svelte/icons/rotate-ccw";
  import VolumeIcon from "@lucide/svelte/icons/volume-2";
  import VolumeOffIcon from "@lucide/svelte/icons/volume-x";
  import CloseIcon from "@lucide/svelte/icons/x";
  import "../../app.css";
  import {
    clock,
    closeOverlay,
    getState,
    onState,
    openMain,
    overlayReady,
    replayLengths,
    saveReplay,
    setSettings,
    span,
    takeScreenshot,
    toggleDesktopAudio,
    toggleMic,
    togglePause,
    toggleRecording,
    type AppState,
    type Quality,
    type Settings,
  } from "$lib/api";

  let app = $state<AppState | null>(null);
  let failure = $state("");
  let now = $state(Date.now());
  let recorded = $state<{ seconds: number; at: number; paused: boolean } | null>(null);
  const elapsed = $derived(
    recorded ? recorded.seconds + (recorded.paused ? 0 : Math.max(0, now - recorded.at) / 1000) : 0,
  );

  const presets: Quality[] = ["low", "medium", "high", "ultra"];

  function accept(state: AppState) {
    const { recordedSeconds, paused } = state.status;
    recorded = recordedSeconds === null ? null : { seconds: recordedSeconds, at: Date.now(), paused };
    app = state;
  }

  async function run(action: () => Promise<unknown>) {
    failure = "";
    try {
      await action();
      accept(await getState());
    } catch (error) {
      failure = String(error);
    }
  }

  const change = (settings: Settings) => run(async () => accept(await setSettings(settings)));

  onMount(() => {
    getState().then((state) => {
      accept(state);
      // Shown only once there's something to show.
      requestAnimationFrame(() => overlayReady());
    });
    const tick = setInterval(() => {
      now = Date.now();
      getState().then(accept);
    }, 1000);
    const stop = onState(accept);
    // Switching to another program closes it, like pressing Escape.
    const blur = () => closeOverlay();
    window.addEventListener("blur", blur);
    return () => {
      clearInterval(tick);
      window.removeEventListener("blur", blur);
      stop.then((unlisten) => unlisten());
    };
  });
</script>

<svelte:window
  onkeydown={(event) => {
    if (event.key === "Escape") closeOverlay();
  }}
/>

{#if app}
  {@const { settings, status } = app}
  {@const keys = settings.hotkeys}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div
    class="shade"
    onclick={(event) => {
      if (event.target === event.currentTarget) closeOverlay();
    }}
  >
    <div class="sheet" role="dialog" aria-label="Iterum">
      <header>
        <h1>Iterum</h1>
        <span class="where">
          {#if status.game}{status.game}{:else if settings.source.kind === "games"}Game{:else}Desktop{/if}
        </span>
        <button class="icon" aria-label="Open Iterum" title="Open Iterum" onclick={() => openMain()}>
          <OpenIcon size={17} />
        </button>
        <button class="icon" aria-label="Close" title="Close" onclick={() => closeOverlay()}>
          <CloseIcon size={18} />
        </button>
      </header>

      <div class="actions">
        <button disabled={!status.replaying} onclick={() => run(saveReplay)}>
          <SaveIcon size={22} />
          <span>Save replay</span>
          <small class="numeric">
            {status.replaying ? clock(Math.min(status.bufferedSeconds, settings.replaySeconds)) : "Off"}
          </small>
          {#if keys.saveReplay}<kbd>{keys.saveReplay}</kbd>{/if}
        </button>
        <button class:live={status.recording} onclick={() => run(toggleRecording)}>
          <span class="dot"></span>
          <span>{status.recording ? "Stop recording" : "Start recording"}</span>
          <small class="numeric">{status.recording ? clock(elapsed) : ""}</small>
          {#if keys.toggleRecording}<kbd>{keys.toggleRecording}</kbd>{/if}
        </button>
        <button onclick={() => run(takeScreenshot)}>
          <CameraIcon size={22} />
          <span>Screenshot</span>
          <small></small>
          {#if keys.screenshot}<kbd>{keys.screenshot}</kbd>{/if}
        </button>
      </div>

      <div class="toggles">
        {#if status.recording}
          <button onclick={() => run(togglePause)}>
            {#if status.paused}<PlayIcon size={17} />Resume{:else}<PauseIcon size={17} />Pause{/if}
          </button>
        {/if}
        {#if settings.microphone}
          <button class:off={status.micMuted} onclick={() => run(toggleMic)}>
            {#if status.micMuted}<MicOffIcon size={17} />Microphone muted{:else}<MicIcon size={17} />Microphone{/if}
          </button>
        {/if}
        {#if settings.systemAudio}
          <button class:muted={status.desktopMuted} onclick={() => run(toggleDesktopAudio)}>
            {#if status.desktopMuted}
              <VolumeOffIcon size={17} />Desktop audio muted
            {:else}
              <VolumeIcon size={17} />Desktop audio
            {/if}
          </button>
        {/if}
      </div>

      <div class="panel">
        <label class="row">
          <span>Instant replay</span>
          <input
            type="checkbox"
            role="switch"
            checked={settings.replayEnabled}
            disabled={status.recording}
            onchange={(e) => change({ ...settings, replayEnabled: e.currentTarget.checked })}
          />
        </label>
        <label class="row">
          <span>Replay length</span>
          <select
            value={settings.replaySeconds}
            onchange={(e) => change({ ...settings, replaySeconds: Number(e.currentTarget.value) })}
          >
            {#each replayLengths as seconds}
              <option value={seconds}>{span(seconds)}</option>
            {/each}
          </select>
        </label>
        <div class="row">
          <span>Quality</span>
          <div class="choice" role="radiogroup" aria-label="Quality">
            {#each presets as preset}
              {@const video = app.quality[preset]}
              <button
                role="radio"
                aria-checked={settings.quality === preset}
                disabled={status.recording}
                title="{video.height}p {video.fps} fps"
                onclick={() => change({ ...settings, quality: preset })}
              >
                {preset[0].toUpperCase() + preset.slice(1)}
              </button>
            {/each}
          </div>
        </div>
        {#if settings.gameFeatures}
          <div class="row">
            <span>Capture</span>
            <div class="choice" role="radiogroup" aria-label="Capture">
              <button
                role="radio"
                aria-checked={settings.source.kind === "games"}
                disabled={status.recording}
                onclick={() => change({ ...settings, source: { kind: "games" } })}
              >
                <GamepadIcon size={15} />Game
              </button>
              <button
                role="radio"
                aria-checked={settings.source.kind === "screen"}
                disabled={status.recording}
                onclick={() => change({ ...settings, source: { kind: "screen", monitor: 0 } })}
              >
                <MonitorIcon size={15} />Desktop
              </button>
            </div>
          </div>
        {/if}
      </div>

      <footer>
        <span class="failure" role="status">{failure}</span>
        <span>{app.quality.current.height}p {app.quality.current.fps} fps</span>
        {#if keys.overlay}<kbd>{keys.overlay}</kbd>{/if}
      </footer>
    </div>
  </div>
{/if}

<style>
  :global(html),
  :global(body) {
    background: transparent;
  }

  .shade {
    position: fixed;
    inset: 0;
    display: grid;
    place-items: center;
    background: rgb(13 10 16 / 0.55);
    animation: fade 140ms ease-out;
  }
  .sheet {
    width: min(40rem, calc(100vw - 3rem));
    padding: 1.25rem 1.5rem 1rem;
    border: 1px solid var(--line);
    border-radius: 16px;
    background: color-mix(in srgb, var(--surface) 96%, transparent);
    box-shadow: 0 24px 80px rgb(0 0 0 / 0.5);
    animation: rise 180ms cubic-bezier(0.2, 0.8, 0.2, 1);
  }
  @keyframes fade {
    from {
      opacity: 0;
    }
  }
  @keyframes rise {
    from {
      opacity: 0;
      translate: 0 10px;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .shade,
    .sheet {
      animation: none;
    }
  }

  header {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    margin-bottom: 1rem;
  }
  h1 {
    margin: 0;
    font-size: var(--step-1);
    font-weight: 700;
  }
  .where {
    margin-right: auto;
    color: var(--dim);
    font-size: var(--step--1);
  }
  .icon {
    display: grid;
    place-items: center;
    width: 2rem;
    height: 2rem;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--dim);
  }
  .icon:hover {
    background: var(--raised);
    color: var(--bone);
  }

  .actions {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 0.75rem;
  }
  .actions button {
    display: grid;
    justify-items: center;
    gap: 0.35rem;
    padding: 1rem 0.5rem 0.8rem;
    border: 1px solid var(--line);
    border-radius: 12px;
    background: var(--ink);
  }
  .actions button:hover:not(:disabled) {
    border-color: var(--dim);
  }
  .actions button:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .actions span {
    font-weight: 600;
  }
  .actions small {
    min-height: 1.2em;
    color: var(--dim);
    font-size: var(--step--1);
  }
  .dot {
    width: 22px;
    height: 22px;
    border: 6px solid var(--ink);
    border-radius: 50%;
    outline: 2px solid var(--coral);
    background: var(--coral);
  }
  .actions button.live:not(:disabled) {
    border-color: var(--coral);
  }
  .live .dot {
    border-radius: 5px;
  }
  kbd {
    padding: 0.1rem 0.45rem;
    border: 1px solid var(--line);
    border-radius: 5px;
    font: inherit;
    font-size: var(--step--1);
    color: var(--dim);
  }

  .toggles {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin: 0.75rem 0 0.25rem;
  }
  .toggles button {
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.45rem 0.8rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: transparent;
    font-size: var(--step--1);
  }
  .toggles button:hover {
    border-color: var(--dim);
  }
  .toggles .off {
    color: var(--dim);
  }
  .toggles .muted {
    border-color: var(--coral);
    color: var(--coral);
  }

  .panel {
    gap: 0;
    max-width: none;
    padding-bottom: 0;
  }
  .panel .choice button {
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
  }

  footer {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    margin-top: 0.85rem;
    color: var(--dim);
    font-size: var(--step--1);
  }
  .failure {
    margin-right: auto;
    color: var(--coral);
  }
</style>
