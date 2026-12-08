<script lang="ts">
  import RestoreIcon from "@lucide/svelte/icons/copy";
  import MinimizeIcon from "@lucide/svelte/icons/minus";
  import MaximizeIcon from "@lucide/svelte/icons/square";
  import CloseIcon from "@lucide/svelte/icons/x";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { clock } from "./api";

  interface Props {
    /** Seconds the recording in progress has been running, if there is one. */
    recording: number | null;
    paused: boolean;
  }
  let { recording, paused }: Props = $props();

  const appWindow = getCurrentWindow();
  let maximized = $state(false);

  $effect(() => {
    const sync = () => appWindow.isMaximized().then((value) => (maximized = value));
    sync();
    const stop = appWindow.onResized(sync);
    return () => void stop.then((unlisten) => unlisten());
  });
</script>

<!-- Only the bar itself drags the window, so what sits on it lets clicks through. -->
<header data-tauri-drag-region>
  <span class="brand">
    <svg viewBox="160 160 704 704" aria-hidden="true">
      <path class="track" d="M 303.4 720.6 A 295 295 0 1 1 720.6 720.6" />
      <path class="lit" d="M 303.4 720.6 A 295 295 0 0 1 512 217" />
      <circle class="handle" cx="512" cy="217" r="70" />
      <circle class="core" cx="512" cy="512" r="96" />
    </svg>
    Crystoleum
  </span>

  {#if recording !== null}
    <span class="recording numeric" class:paused role="status">
      <span class="dot"></span>
      {paused ? "Paused" : clock(recording)}
    </span>
  {/if}

  <div class="window">
    <button aria-label="Minimize" onclick={() => appWindow.minimize()}><MinimizeIcon size={16} /></button>
    <button aria-label={maximized ? "Restore" : "Maximize"} onclick={() => appWindow.toggleMaximize()}>
      {#if maximized}<RestoreIcon size={13} />{:else}<MaximizeIcon size={13} />{/if}
    </button>
    <button class="close" aria-label="Close" onclick={() => appWindow.close()}><CloseIcon size={16} /></button>
  </div>
</header>

<style>
  header {
    display: flex;
    align-items: center;
    gap: 1rem;
    height: 100%;
    padding-left: 1.1rem;
    background: var(--surface);
    border-bottom: 1px solid var(--line);
  }

  .brand,
  .recording {
    display: flex;
    align-items: center;
    pointer-events: none;
  }
  .brand {
    gap: 0.55rem;
    font-weight: 700;
    font-variation-settings: "wdth" 80;
    letter-spacing: 0.01em;
  }
  svg {
    width: 1.15rem;
    height: 1.15rem;
  }
  path {
    fill: none;
    stroke-width: 84;
    stroke-linecap: round;
  }
  .track {
    stroke: var(--line);
  }
  .lit {
    stroke: var(--amber);
  }
  .handle {
    fill: var(--surface);
    stroke: var(--amber);
    stroke-width: 44;
  }
  .core {
    fill: var(--bone);
  }

  .recording {
    gap: 0.45rem;
    font-size: var(--step--1);
    color: var(--coral);
  }
  .dot {
    width: 0.5rem;
    aspect-ratio: 1;
    border-radius: 50%;
    background: var(--coral);
    animation: blink 1.6s ease-in-out infinite;
  }
  @keyframes blink {
    50% {
      opacity: 0.35;
    }
  }
  .paused .dot {
    border-radius: 1px;
    background: var(--dim);
    animation: none;
  }

  .window {
    display: flex;
    height: 100%;
    margin-left: auto;
  }
  .window button {
    display: grid;
    place-items: center;
    width: 2.9rem;
    border: 0;
    background: transparent;
    color: var(--dim);
  }
  .window button:hover {
    background: var(--raised);
    color: var(--bone);
  }
  .window .close:hover {
    background: var(--coral);
    color: var(--ink);
  }

  @media (prefers-reduced-motion: reduce) {
    .dot {
      animation: none;
    }
  }
</style>
