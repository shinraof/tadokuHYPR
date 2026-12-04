<script lang="ts">
  import { platform } from '@tauri-apps/plugin-os';
  import { fade } from 'svelte/transition';
  import EmulatorsTab from '$lib/components/runtime/EmulatorsTab.svelte';
  import PrefixesTab from '$lib/components/runtime/PrefixesTab.svelte';
  import RunnersTab from '$lib/components/runtime/RunnersTab.svelte';
  import { runtimeStore } from '$lib/stores/runtime.svelte';

  type RuntimeTabId = 'runners' | 'prefixes' | 'emulators';

  const isLinux = $derived(platform() === 'linux');
  let selectedTab = $state<RuntimeTabId>('runners');

  $effect(() => {
    if (!isLinux && selectedTab !== 'emulators') {
      selectedTab = 'emulators';
    }
  });
</script>

<div class="container">
  <div class="content" in:fade={{ duration: 100 }}>
    <div class="header">
      <div class="header-content">
        <h1>{isLinux ? 'Runtime' : 'Emulators'}</h1>
        <p>
          {isLinux
            ? 'Manage Proton/Wine runners, prefixes, and console emulator runtimes'
            : 'Configure console and PC-98 emulator runtimes'}
        </p>
      </div>
      {#if isLinux && runtimeStore.activeTask}
        <button
          class="console-trigger"
          onclick={() => (runtimeStore.consoleOpen = true)}
        >
          <i
            class={runtimeStore.activeTask.running
              ? 'fa-solid fa-spinner fa-spin'
              : 'fa-solid fa-terminal'}
          ></i>
          {runtimeStore.activeTask.running ? 'Task Running' : 'Last Task Log'}
        </button>
      {/if}
    </div>

    <div class="tab-bar">
      {#if isLinux}
        <button
          class:active={selectedTab === 'runners'}
          onclick={() => (selectedTab = 'runners')}
        >
          Runners
        </button>
        <button
          class:active={selectedTab === 'prefixes'}
          onclick={() => (selectedTab = 'prefixes')}
        >
          Prefixes
        </button>
      {/if}
      <button
        class:active={selectedTab === 'emulators'}
        onclick={() => (selectedTab = 'emulators')}
      >
        Emulators
      </button>
    </div>

    {#if selectedTab === 'runners' && isLinux}
      <RunnersTab />
    {:else if selectedTab === 'prefixes' && isLinux}
      <PrefixesTab />
    {:else if selectedTab === 'emulators'}
      <EmulatorsTab />
    {/if}
  </div>
</div>

<style>
  .container {
    padding-bottom: 2rem;
    width: 100%;
    height: 100%;
    overflow-y: auto;
    box-sizing: border-box;
  }

  .content {
    display: flex;
    flex-direction: column;
    width: 100%;
    max-width: 1000px;
    margin: 0 auto;
    gap: 1.25rem;
    padding: 0 2rem;
  }

  .header {
    display: flex;
    justify-content: space-between;
    align-items: flex-end;
    gap: 1rem;
    flex-wrap: wrap;
  }

  .header-content {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }

  .header h1 {
    font-size: 2.25rem;
    font-weight: 700;
    color: var(--main-text);
    letter-spacing: -0.02em;
  }

  .header p {
    color: var(--secondary-text);
    font-size: 1rem;
    opacity: 0.8;
  }

  .console-trigger {
    background: var(--accent);
    border: 1px solid rgba(255, 255, 255, 0.12);
    color: var(--main-text);
    padding: 0.55rem 1rem;
    border-radius: var(--small-radius);
    font-size: 0.88rem;
    font-weight: 600;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
  }

  .console-trigger:hover {
    background: color-mix(in srgb, var(--accent), white 8%);
  }

  .tab-bar {
    display: flex;
    gap: 1.25rem;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
  }

  .tab-bar button {
    background: transparent;
    color: var(--secondary-text);
    border: 0;
    padding: 0.75rem 0.5rem;
    font-size: 1.15rem;
    font-weight: 600;
    position: relative;
    cursor: pointer;
    transition: color 0.2s ease;
  }

  .tab-bar button:hover,
  .tab-bar button.active {
    color: var(--main-text);
  }

  .tab-bar button::after {
    content: '';
    position: absolute;
    bottom: -1px;
    left: 0;
    height: 3px;
    width: 100%;
    background-color: var(--secondary);
    transform: scaleX(0);
    transform-origin: left;
    transition:
      transform 0.25s ease,
      opacity 0.25s ease;
    opacity: 0;
    border-radius: 2px;
  }

  .tab-bar button:hover::after,
  .tab-bar button.active::after {
    transform: scaleX(1);
    opacity: 1;
  }
</style>
