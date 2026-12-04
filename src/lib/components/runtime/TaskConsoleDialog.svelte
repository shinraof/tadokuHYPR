<script lang="ts">
  import CloseIcon from '$lib/components/CloseIcon.svelte';
  import { runtimeStore } from '$lib/stores/runtime.svelte';

  let logBox: HTMLDivElement | undefined = $state();

  const task = $derived(runtimeStore.activeTask);
  const show = $derived(runtimeStore.consoleOpen && task !== null);

  $effect(() => {
    if (task?.logs.length && logBox) {
      logBox.scrollTop = logBox.scrollHeight;
    }
  });

  function closeModal() {
    runtimeStore.consoleOpen = false;
  }

  function handleBackdropMouseDown(e: MouseEvent) {
    if ((e.target as HTMLElement)?.classList.contains('modal')) {
      closeModal();
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<section
  class="modal"
  class:open={show}
  onmousedown={handleBackdropMouseDown}
>
  {#if task}
    <section class="modal__content">
      <header>
        <div class="header-title">
          <span
            class="status-dot"
            class:running={task.running}
            class:success={task.success === true}
            class:failed={task.success === false}
          ></span>
          <h3 class="title">{task.title}</h3>
        </div>
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <span class="close-btn" onclick={closeModal} title="Hide console">
          <CloseIcon style="font-size: 24px;" />
        </span>
      </header>

      <section class="dialog-content">
        <div class="progress-meta">
          <span class="step-label">
            Step {Math.min(task.stepIndex + 1, Math.max(task.steps.length, 1))}/{Math.max(
              task.steps.length,
              1,
            )}: {task.stepLabel}
          </span>
          <span class="progress-detail">
            {#if task.detail}
              {task.detail} ·
            {/if}
            {task.percent}%
          </span>
        </div>

        <div class="progress-track">
          <div
            class="progress-fill"
            class:success={task.success === true}
            class:failed={task.success === false}
            style="width: {task.percent}%"
          ></div>
        </div>

        <div class="log-panel" bind:this={logBox}>
          {#if task.logs.length === 0}
            <div class="log-line muted">Waiting for output...</div>
          {:else}
            {#each task.logs as entry, idx (idx)}
              <div class="log-line {entry.level}">
                <span class="log-level">[{entry.level.toUpperCase()}]</span>
                <span class="log-text">{entry.line}</span>
              </div>
            {/each}
          {/if}
        </div>

        {#if task.success === false && task.error}
          <div class="status-banner error">
            <i class="fa-solid fa-circle-exclamation"></i>
            <span>{task.error}</span>
          </div>
        {:else if task.success === true}
          <div class="status-banner success">
            <i class="fa-solid fa-circle-check"></i>
            <span>Completed successfully.</span>
          </div>
        {/if}

        <div class="actions">
          {#if task.running}
            <button
              class="btn btn-danger"
              onclick={() => runtimeStore.cancelActiveTask()}
            >
              <i class="fa-solid fa-stop"></i>
              Cancel
            </button>
            <button class="btn btn-secondary" onclick={closeModal}>
              Run in Background
            </button>
          {:else}
            <button class="btn btn-primary" onclick={closeModal}>Close</button>
          {/if}
        </div>
      </section>
    </section>
  {/if}
</section>

<style>
  .modal {
    position: fixed;
    height: 100%;
    width: 100%;
    z-index: 50;
    top: 0;
    left: 0;
    display: flex;
    justify-content: center;
    align-items: center;
    color: var(--main-text);
    background: rgba(0, 0, 0, 0.65);
    opacity: 0;
    pointer-events: none;
    transition: opacity 0.2s ease-in-out;
  }

  .modal.open {
    opacity: 1;
    pointer-events: all;
  }

  .modal__content {
    background-color: var(--main-background);
    border: 1px solid rgba(255, 255, 255, 0.1);
    padding: 1.25rem;
    width: 680px;
    max-width: 92%;
    border-radius: var(--big-radius);
    display: flex;
    flex-direction: column;
    transform: translateY(20px) scale(0.96);
    transition: transform 0.2s ease-in-out;
    box-shadow: 0 12px 40px rgba(0, 0, 0, 0.45);
  }

  .modal.open .modal__content {
    transform: translateY(0) scale(1);
  }

  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 0 0.5rem 0.75rem 0.5rem;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
  }

  .header-title {
    display: flex;
    align-items: center;
    gap: 0.65rem;
  }

  .status-dot {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--secondary-text);
    flex-shrink: 0;
  }

  .status-dot.running {
    background: var(--primary);
    box-shadow: 0 0 8px var(--primary);
    animation: pulse 1.4s ease-in-out infinite;
  }

  .status-dot.success {
    background: #9ece6a;
  }

  .status-dot.failed {
    background: #f7768e;
  }

  @keyframes pulse {
    0%,
    100% {
      opacity: 1;
    }
    50% {
      opacity: 0.4;
    }
  }

  .title {
    margin: 0;
    font-size: 1.2rem;
    font-weight: 600;
    color: var(--main-text);
  }

  .close-btn {
    color: var(--secondary-text);
    cursor: pointer;
    transition: color 0.2s ease;
  }

  .close-btn:hover {
    color: var(--main-text);
  }

  .dialog-content {
    display: flex;
    flex-direction: column;
    gap: 0.875rem;
    margin-top: 1rem;
  }

  .progress-meta {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 1rem;
    font-size: 0.875rem;
  }

  .step-label {
    font-weight: 500;
    color: var(--main-text);
  }

  .progress-detail {
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', 'Courier New', monospace;
    font-size: 0.8rem;
    color: var(--secondary-text);
    white-space: nowrap;
  }

  .progress-track {
    width: 100%;
    height: 8px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.08);
    overflow: hidden;
  }

  .progress-fill {
    height: 100%;
    background: var(--primary);
    border-radius: 999px;
    transition: width 0.15s ease;
  }

  .progress-fill.success {
    background: #9ece6a;
  }

  .progress-fill.failed {
    background: #f7768e;
  }

  .log-panel {
    background: var(--accent);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: var(--small-radius);
    padding: 0.75rem;
    height: 240px;
    overflow-y: auto;
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', 'Courier New', monospace;
    font-size: 0.78rem;
    line-height: 1.5;
    user-select: text;
    -webkit-user-select: text;
  }

  .log-line {
    display: flex;
    gap: 0.5rem;
    word-break: break-word;
  }

  .log-line.muted {
    color: var(--secondary-text);
    opacity: 0.7;
  }

  .log-level {
    color: var(--secondary-text);
    flex-shrink: 0;
  }

  .log-line.warn .log-level,
  .log-line.warn .log-text {
    color: #e0af68;
  }

  .log-line.error .log-level,
  .log-line.error .log-text {
    color: #f7768e;
  }

  .status-banner {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    padding: 0.625rem 0.875rem;
    border-radius: var(--small-radius);
    font-size: 0.875rem;
  }

  .status-banner.error {
    background: rgba(247, 118, 142, 0.12);
    border: 1px solid rgba(247, 118, 142, 0.35);
    color: #f7768e;
  }

  .status-banner.success {
    background: rgba(158, 206, 106, 0.12);
    border: 1px solid rgba(158, 206, 106, 0.35);
    color: #9ece6a;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 0.75rem;
    margin-top: 0.25rem;
  }

  .btn {
    border: none;
    border-radius: var(--small-radius);
    padding: 0.55rem 1.1rem;
    font-size: 0.9rem;
    font-weight: 600;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
    color: #fff;
    transition:
      filter 0.2s ease,
      background-color 0.2s ease;
  }

  .btn:hover {
    filter: brightness(1.08);
  }

  .btn-primary {
    background: var(--primary);
  }

  .btn-secondary {
    background: var(--accent);
    color: var(--main-text);
    border: 1px solid rgba(255, 255, 255, 0.12);
  }

  .btn-danger {
    background: #ef4444;
  }
</style>
