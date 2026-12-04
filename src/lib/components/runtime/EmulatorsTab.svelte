<script lang="ts">
  import { onMount } from 'svelte';
  import { open } from '@tauri-apps/plugin-dialog';
  import { revealItemInDir } from '@tauri-apps/plugin-opener';
  import { toast } from 'svelte-sonner';
  import { runtimeStore } from '$lib/stores/runtime.svelte';
  import type { EmulatorPlatform, EmulatorsSettings } from '$lib/types';

  type ConsoleKey = Exclude<EmulatorPlatform, 'pc98'>;

  const CONSOLES: Array<{
    key: ConsoleKey;
    label: string;
    subtitle: string;
    pathPlaceholder: string;
    argsPlaceholder: string;
    note?: string;
  }> = [
    {
      key: 'psx',
      label: 'PlayStation (PSX)',
      subtitle: 'DuckStation (AppImage, binary, .exe, or flatpak run cmd)',
      pathPlaceholder: '/path/to/DuckStation-x64.AppImage',
      argsPlaceholder: '-batch -fullscreen',
    },
    {
      key: 'ps2',
      label: 'PlayStation 2 (PS2)',
      subtitle: 'PCSX2 (AppImage, binary, .exe, or flatpak run cmd)',
      pathPlaceholder: '/path/to/pcsx2-Qt.AppImage',
      argsPlaceholder: '-batch -fullscreen',
    },
    {
      key: 'ps3',
      label: 'PlayStation 3 (PS3)',
      subtitle: 'RPCS3 (supports 9-char %RPCS3_GAMEID% or EBOOT.BIN)',
      pathPlaceholder: '/path/to/rpcs3-linux-x86_64.AppImage',
      argsPlaceholder: '--fullscreen',
      note: '--no-gui is added automatically unless already included',
    },
    {
      key: 'psp',
      label: 'PlayStation Portable (PSP)',
      subtitle: 'PPSSPP (PPSSPPSDL / PPSSPPWindows)',
      pathPlaceholder: '/usr/bin/PPSSPPSDL',
      argsPlaceholder: '--fullscreen',
    },
    {
      key: 'switch',
      label: 'Nintendo Switch',
      subtitle: 'Ryujinx / Eden / Citron',
      pathPlaceholder: '/path/to/Ryujinx',
      argsPlaceholder: '-f',
    },
  ];

  function cloneEmulators(src: EmulatorsSettings): EmulatorsSettings {
    return {
      psx: { ...src.psx },
      ps2: { ...src.ps2 },
      ps3: { ...src.ps3 },
      psp: { ...src.psp },
      switch: { ...src.switch },
      pc98: { ...src.pc98 },
    };
  }

  let draft = $state<EmulatorsSettings | null>(null);
  let saving = $state(false);
  let checkingBios = $state(false);

  const current = $derived(
    draft ?? cloneEmulators(runtimeStore.emulatorsSettings),
  );
  const dirty = $derived(draft !== null);

  onMount(() => {
    void Promise.all([
      runtimeStore.refreshEmulatorsSettings(),
      runtimeStore.refreshPc98BiosStatus(),
    ]);
  });

  function mutate(updater: (next: EmulatorsSettings) => void) {
    const next = cloneEmulators(current);
    updater(next);
    draft = next;
  }

  async function saveSettings() {
    saving = true;
    try {
      await runtimeStore.saveEmulatorsSettings(current);
      draft = null;
    } finally {
      saving = false;
    }
  }

  function revertSettings() {
    draft = null;
  }

  async function browseExecutable(title: string): Promise<string | null> {
    const selected = await open({
      multiple: false,
      directory: false,
      title,
    });
    return typeof selected === 'string' && selected ? selected : null;
  }

  async function browseConsolePath(key: ConsoleKey, label: string) {
    const path = await browseExecutable(`Select ${label} Executable`);
    if (path) {
      mutate((cfg) => {
        cfg[key].path = path;
      });
    }
  }

  async function browsePc98Field(
    field: 'retroarch_path' | 'core_path' | 'system_path',
    title: string,
    directory: boolean,
  ) {
    const selected = await open({
      multiple: false,
      directory,
      title,
    });
    if (typeof selected === 'string' && selected) {
      mutate((cfg) => {
        cfg.pc98[field] = selected;
      });
    }
  }

  async function refreshBios() {
    checkingBios = true;
    try {
      await runtimeStore.refreshPc98BiosStatus();
    } finally {
      checkingBios = false;
    }
  }

  async function openNp2kaiDir() {
    const dir =
      runtimeStore.pc98BiosStatus?.np2kai_dir ||
      runtimeStore.pc98BiosStatus?.resolved_system_dir;
    if (!dir) return;
    try {
      await revealItemInDir(dir);
    } catch (error) {
      toast.error(`Failed to open BIOS directory: ${error}`);
    }
  }
</script>

<div class="emulators-tab">
  <div class="action-bar">
    <div class="bar-info">
      <span class="bar-title">
        <i class="fa-solid fa-gamepad"></i>
        Cross-Platform Emulator Configuration
      </span>
      {#if dirty}
        <span class="dirty-badge">Unsaved changes</span>
      {/if}
    </div>
    <div class="bar-actions">
      {#if dirty}
        <button
          type="button"
          class="btn secondary"
          onclick={revertSettings}
          disabled={saving}
        >
          Revert
        </button>
      {/if}
      <button
        type="button"
        class="btn primary"
        onclick={saveSettings}
        disabled={saving || !dirty}
      >
        <i
          class={saving
            ? 'fa-solid fa-spinner fa-spin'
            : 'fa-solid fa-floppy-disk'}
        ></i>
        {saving ? 'Saving...' : 'Save Emulator Settings'}
      </button>
    </div>
  </div>

  <!-- Console Emulators Grid -->
  <div class="consoles-grid">
    {#each CONSOLES as consoleDef (consoleDef.key)}
      {@const entry = current[consoleDef.key]}
      {@const configured = Boolean(entry.path.trim())}
      <div class="emu-card">
        <div class="emu-card-header">
          <div>
            <h3>{consoleDef.label}</h3>
            <p class="emu-sub">{consoleDef.subtitle}</p>
          </div>
          <span
            class="status-pill"
            class:configured
            class:unconfigured={!configured}
          >
            {configured ? 'Configured' : 'Not configured'}
          </span>
        </div>

        <div class="field-group">
          <label for={`emu-${consoleDef.key}-path`}>Executable / Command</label>
          <div class="input-row">
            <input
              id={`emu-${consoleDef.key}-path`}
              type="text"
              class="mono"
              value={entry.path}
              placeholder={consoleDef.pathPlaceholder}
              oninput={(e) => {
                const v = e.currentTarget.value;
                mutate((cfg) => {
                  cfg[consoleDef.key].path = v;
                });
              }}
            />
            <button
              type="button"
              class="btn secondary"
              onclick={() => browseConsolePath(consoleDef.key, consoleDef.label)}
            >
              Browse
            </button>
            {#if entry.path}
              <button
                type="button"
                class="btn secondary"
                onclick={() =>
                  mutate((cfg) => {
                    cfg[consoleDef.key].path = '';
                  })}
              >
                Clear
              </button>
            {/if}
          </div>
        </div>

        <div class="field-group">
          <label for={`emu-${consoleDef.key}-args`}>Default Arguments</label>
          <input
            id={`emu-${consoleDef.key}-args`}
            type="text"
            class="mono"
            value={entry.args}
            placeholder={consoleDef.argsPlaceholder}
            oninput={(e) => {
              const v = e.currentTarget.value;
              mutate((cfg) => {
                cfg[consoleDef.key].args = v;
              });
            }}
          />
          {#if consoleDef.note}
            <span class="field-hint">{consoleDef.note}</span>
          {/if}
        </div>
      </div>
    {/each}
  </div>

  <!-- PC-98 Card (RetroArch + NP2kai) -->
  <section class="pc98-card">
    <div class="emu-card-header">
      <div>
        <h3>NEC PC-9801 / PC-9821 (RetroArch + NP2kai)</h3>
        <p class="emu-sub">
          Automatically groups multi-floppy sets, generates <code>.cmd</code> /
          <code>.m3u</code> launch scripts for HDD + CD combinations, and isolates
          per-game saves &amp; hardware options.
        </p>
      </div>
      <span
        class="status-pill"
        class:configured={Boolean(
          current.pc98.retroarch_path.trim() && current.pc98.core_path.trim(),
        )}
        class:unconfigured={!(
          current.pc98.retroarch_path.trim() && current.pc98.core_path.trim()
        )}
      >
        {current.pc98.retroarch_path.trim() && current.pc98.core_path.trim()
          ? 'Configured'
          : 'Not configured'}
      </span>
    </div>

    <div class="pc98-fields">
      <div class="field-group">
        <label for="pc98-retroarch">RetroArch Executable</label>
        <div class="input-row">
          <input
            id="pc98-retroarch"
            type="text"
            class="mono"
            value={current.pc98.retroarch_path}
            placeholder="/usr/bin/retroarch (or retroarch.exe / AppImage)"
            oninput={(e) => {
              const v = e.currentTarget.value;
              mutate((cfg) => {
                cfg.pc98.retroarch_path = v;
              });
            }}
          />
          <button
            type="button"
            class="btn secondary"
            onclick={() =>
              browsePc98Field(
                'retroarch_path',
                'Select RetroArch Executable',
                false,
              )}
          >
            Browse
          </button>
          {#if current.pc98.retroarch_path}
            <button
              type="button"
              class="btn secondary"
              onclick={() =>
                mutate((cfg) => {
                  cfg.pc98.retroarch_path = '';
                })}
            >
              Clear
            </button>
          {/if}
        </div>
      </div>

      <div class="field-group">
        <label for="pc98-core">NP2kai Libretro Core</label>
        <div class="input-row">
          <input
            id="pc98-core"
            type="text"
            class="mono"
            value={current.pc98.core_path}
            placeholder="/usr/lib/libretro/np2kai_libretro.so (or .dll)"
            oninput={(e) => {
              const v = e.currentTarget.value;
              mutate((cfg) => {
                cfg.pc98.core_path = v;
              });
            }}
          />
          <button
            type="button"
            class="btn secondary"
            onclick={() =>
              browsePc98Field('core_path', 'Select np2kai_libretro Core', false)}
          >
            Browse
          </button>
          {#if current.pc98.core_path}
            <button
              type="button"
              class="btn secondary"
              onclick={() =>
                mutate((cfg) => {
                  cfg.pc98.core_path = '';
                })}
            >
              Clear
            </button>
          {/if}
        </div>
      </div>

      <div class="field-group">
        <label for="pc98-system">System / BIOS Directory (optional)</label>
        <div class="input-row">
          <input
            id="pc98-system"
            type="text"
            class="mono"
            value={current.pc98.system_path}
            placeholder={runtimeStore.pc98BiosStatus?.resolved_system_dir ||
              'Default managed BIOS directory'}
            oninput={(e) => {
              const v = e.currentTarget.value;
              mutate((cfg) => {
                cfg.pc98.system_path = v;
              });
            }}
          />
          <button
            type="button"
            class="btn secondary"
            onclick={() =>
              browsePc98Field(
                'system_path',
                'Select RetroArch System/BIOS Directory',
                true,
              )}
          >
            Browse
          </button>
          {#if current.pc98.system_path}
            <button
              type="button"
              class="btn secondary"
              onclick={() =>
                mutate((cfg) => {
                  cfg.pc98.system_path = '';
                })}
            >
              Clear
            </button>
          {/if}
        </div>
        {#if runtimeStore.pc98BiosStatus}
          <span class="field-hint mono">
            Expected np2kai BIOS folder: {runtimeStore.pc98BiosStatus.np2kai_dir}
          </span>
        {/if}
      </div>

      <div class="field-group">
        <label for="pc98-args">Additional RetroArch Arguments</label>
        <input
          id="pc98-args"
          type="text"
          class="mono"
          value={current.pc98.args}
          placeholder="-f"
          oninput={(e) => {
            const v = e.currentTarget.value;
            mutate((cfg) => {
              cfg.pc98.args = v;
            });
          }}
        />
      </div>
    </div>

    <!-- NP2kai BIOS Check -->
    <div class="bios-box">
      <div class="bios-head">
        <span class="bios-title">NP2kai Font &amp; BIOS Status</span>
        <div class="bios-actions">
          {#if runtimeStore.pc98BiosStatus}
            <button
              type="button"
              class="link-btn"
              onclick={openNp2kaiDir}
            >
              Open BIOS Folder
            </button>
          {/if}
          <button
            type="button"
            class="link-btn"
            onclick={refreshBios}
            disabled={checkingBios}
          >
            {checkingBios ? 'Checking...' : 'Refresh'}
          </button>
        </div>
      </div>

      {#if runtimeStore.pc98BiosStatus}
        <div class="bios-pills">
          {#each runtimeStore.pc98BiosStatus.found_files as f (f)}
            <span class="bios-pill ok">
              <i class="fa-solid fa-check"></i>
              {f}
            </span>
          {/each}
          {#each runtimeStore.pc98BiosStatus.missing_files as m (m)}
            <span class="bios-pill missing">
              <i class="fa-solid fa-triangle-exclamation"></i>
              {m} (missing)
            </span>
          {/each}
        </div>
      {/if}
    </div>
  </section>
</div>

<style>
  .emulators-tab {
    display: flex;
    flex-direction: column;
    gap: 1.25rem;
    padding-bottom: 2rem;
  }

  .action-bar {
    position: sticky;
    top: 0;
    z-index: 4;
    background: var(--accent);
    border: 1px solid rgba(255, 255, 255, 0.1);
    border-radius: var(--big-radius);
    padding: 0.85rem 1.25rem;
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 1rem;
    flex-wrap: wrap;
    box-shadow: 0 4px 16px rgba(0, 0, 0, 0.2);
  }

  .bar-info,
  .bar-actions,
  .bios-actions {
    display: flex;
    align-items: center;
    gap: 0.65rem;
    flex-wrap: wrap;
  }

  .bar-title {
    font-size: 0.95rem;
    font-weight: 600;
    color: var(--main-text);
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
  }

  .dirty-badge {
    font-size: 0.76rem;
    font-weight: 600;
    padding: 0.2rem 0.55rem;
    border-radius: 999px;
    background: rgba(224, 175, 104, 0.18);
    color: #e0af68;
    border: 1px solid rgba(224, 175, 104, 0.35);
  }

  .consoles-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(400px, 1fr));
    gap: 1rem;
  }

  .emu-card,
  .pc98-card {
    background: var(--accent);
    border: 1px solid rgba(255, 255, 255, 0.09);
    border-radius: var(--big-radius);
    padding: 1.2rem 1.35rem;
    display: flex;
    flex-direction: column;
    gap: 0.9rem;
  }

  .emu-card-header {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 0.75rem;
  }

  .emu-card-header h3 {
    margin: 0 0 0.2rem 0;
    font-size: 1.05rem;
    color: var(--main-text);
  }

  .emu-sub {
    margin: 0;
    font-size: 0.8rem;
    color: var(--secondary-text);
    opacity: 0.8;
    line-height: 1.4;
  }

  .status-pill {
    font-size: 0.72rem;
    font-weight: 600;
    padding: 0.18rem 0.55rem;
    border-radius: 999px;
    white-space: nowrap;
  }

  .status-pill.configured {
    background: rgba(158, 206, 106, 0.16);
    color: #9ece6a;
    border: 1px solid rgba(158, 206, 106, 0.35);
  }

  .status-pill.unconfigured {
    background: rgba(255, 255, 255, 0.06);
    color: var(--secondary-text);
    border: 1px solid rgba(255, 255, 255, 0.12);
  }

  .pc98-fields {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 0.9rem 1rem;
  }

  .field-group {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .field-group label {
    font-size: 0.82rem;
    font-weight: 600;
    color: var(--secondary-text);
  }

  .input-row {
    display: flex;
    gap: 0.5rem;
    align-items: center;
  }

  .field-group input {
    background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.14);
    border-radius: var(--small-radius);
    color: var(--main-text);
    padding: 0.5rem 0.65rem;
    font-size: 0.85rem;
  }

  .input-row input {
    flex: 1;
    min-width: 0;
  }

  .mono {
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', monospace;
  }

  .field-hint {
    font-size: 0.74rem;
    color: var(--secondary-text);
    opacity: 0.75;
    word-break: break-all;
  }

  .bios-box {
    background: rgba(0, 0, 0, 0.2);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: var(--small-radius);
    padding: 0.85rem 1rem;
    display: flex;
    flex-direction: column;
    gap: 0.65rem;
  }

  .bios-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
  }

  .bios-title {
    font-size: 0.86rem;
    font-weight: 600;
    color: var(--main-text);
  }

  .link-btn {
    background: none;
    border: none;
    color: var(--primary);
    font-size: 0.78rem;
    text-decoration: underline;
    cursor: pointer;
    padding: 0;
  }

  .bios-pills {
    display: flex;
    flex-wrap: wrap;
    gap: 0.45rem;
  }

  .bios-pill {
    font-size: 0.76rem;
    font-family: 'SF Mono', 'Monaco', 'Cascadia Code', monospace;
    padding: 0.22rem 0.55rem;
    border-radius: 6px;
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
  }

  .bios-pill.ok {
    background: rgba(158, 206, 106, 0.14);
    color: #9ece6a;
    border: 1px solid rgba(158, 206, 106, 0.32);
  }

  .bios-pill.missing {
    background: rgba(224, 175, 104, 0.14);
    color: #e0af68;
    border: 1px solid rgba(224, 175, 104, 0.32);
  }

  .btn {
    border: none;
    border-radius: var(--small-radius);
    padding: 0.48rem 0.9rem;
    font-size: 0.84rem;
    font-weight: 600;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
    white-space: nowrap;
  }

  .btn:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .btn.primary {
    background: var(--primary);
    color: #fff;
  }

  .btn.secondary {
    background: rgba(255, 255, 255, 0.08);
    border: 1px solid rgba(255, 255, 255, 0.14);
    color: var(--main-text);
  }

  @media (max-width: 820px) {
    .consoles-grid,
    .pc98-fields {
      grid-template-columns: 1fr;
    }
  }
</style>
