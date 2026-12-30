<script lang="ts">
  import { getCurrentWindow } from '@tauri-apps/api/window'
  import { api } from './api'
  import { clock } from './format'
  import { app, attempt } from './state.svelte'
  import Icon, { logo } from './ui/Icon.svelte'
  import { tooltip } from './ui/tooltip'

  const win = getCurrentWindow()
  let now = $state(Date.now())
  const status = $derived(app.status)
  const job = $derived(app.exports[0])
  const upload = $derived(app.uploads.find((u) => u.state === 'uploading'))
  const live = $derived(status?.outlets.some((o) => o.phase === 'live'))
  const trouble = $derived(status?.outlets.filter((o) => o.phase === 'retrying').map((o) => o.name) ?? [])

  $effect(() => {
    if (!status?.recording && !status?.streaming) return
    const timer = setInterval(() => (now = Date.now()), 500)
    return () => clearInterval(timer)
  })

  $effect(() => {
    const fit = async () => document.documentElement.classList.toggle('maximized', await win.isMaximized())
    fit()
    const stop = win.onResized(fit)
    return () => stop.then((off) => off())
  })

  function go(tab: 'library' | 'settings') {
    if (app.tab === tab) app.open = null
    app.tab = tab
  }
</script>

<header data-tauri-drag-region>
  <div class="side" data-tauri-drag-region>
    <strong>
      <svg viewBox="0 0 1024 1024" aria-hidden="true"><path d={logo} /></svg>
      sawthat
    </strong>
    {#if status}
      {#if status.game}<span class="game mono">{status.game}</span>{/if}
      {#if status.saving}<span class="mono shimmer">saving</span>{/if}
      {#if job}
        <span class="mono shimmer">exporting {Math.round(job.progress * 100)}%</span>
        <button class="link" onclick={() => api.cancelExport(job.job)}>cancel</button>
      {/if}
      {#if upload}
        <span class="mono shimmer">uploading {Math.round(upload.progress * 100)}%</span>
        <button class="link" onclick={() => attempt(api.cancelUpload(upload.id))}>cancel</button>
      {/if}
      {#if trouble.length}<span class="error mono">{trouble.join(', ')} not live</span>{/if}
      {#if status.error}<span class="error mono" {@attach tooltip(status.error)}>{status.error}</span>{/if}
    {/if}
  </div>

  <nav>
    {#each ['library', 'settings'] as const as tab}
      <button class={{ on: app.tab === tab }} aria-current={app.tab === tab ? 'page' : undefined} onclick={() => go(tab)}>{tab}</button>
    {/each}
  </nav>

  <div class="side end" data-tauri-drag-region>
    {#if status}
      {#if status.clipping}
        <button class="link" {@attach tooltip(`save the last ${status.clipLength}s|${app.settings?.clipping.saveKey ?? ''}`)} onclick={() => api.saveClip()}>save clip</button>
      {/if}
      {#if status.streaming || app.settings?.streaming.channels.some((c) => c.enabled)}
        <button class={['button', 'record', { active: live }]} {@attach tooltip(`${status.streaming ? 'end the stream' : 'start streaming'}|${app.settings?.streaming.startKey ?? ''}`)} onclick={() => api.toggleStream()}>
          <i></i>
          {#if live}<span class="mono">live {clock((now - status.streamingSince) / 1000)}</span>{:else}{status.streaming ? 'connecting' : 'go live'}{/if}
        </button>
      {/if}
      <button class={['button', 'record', { active: status.recording }]} {@attach tooltip(`${status.recording ? 'stop' : 'start'} recording|${app.settings?.recording.startKey ?? ''}`)} onclick={() => api.toggleRecording()}>
        <i></i>
        {#if status.recording}<span class="mono">{clock((now - status.recordingSince) / 1000)}</span>{:else}record{/if}
      </button>
    {/if}
    <div class="window">
      <button class="icon-button" aria-label="minimize" onclick={() => win.minimize()}><Icon name="minimize" /></button>
      <button class="icon-button" aria-label="maximize" onclick={() => win.toggleMaximize()}><Icon name="maximize" size={14} /></button>
      <button class="icon-button" aria-label="close" onclick={() => win.close()}><Icon name="close" /></button>
    </div>
  </div>
</header>

<style>
  header {
    display: flex;
    align-items: center;
    height: 56px;
    padding: 0 12px 0 24px;
    flex: none;
    animation: drop 0.7s 0.1s var(--ease) both;
  }

  strong {
    display: flex;
    align-items: center;
    gap: 10px;
    color: var(--text);
    font-size: 15px;
    font-weight: 600;
    letter-spacing: -0.01em;
    pointer-events: none;
  }

  strong svg {
    width: 18px;
    height: 18px;
    fill: var(--accent);
  }

  nav {
    display: flex;
    gap: 4px;
    margin: 0 24px;
  }

  nav button {
    height: 30px;
    padding: 0 10px;
    font: 12px var(--mono);
    color: var(--dim);
  }

  nav button:hover,
  nav .on {
    color: var(--text);
  }

  .side {
    display: flex;
    align-items: center;
    flex: 1 1 0;
    gap: 16px;
    min-width: 0;
    color: var(--dim);
    white-space: nowrap;
  }

  .end {
    justify-content: flex-end;
  }

  .game,
  .error {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .game::before {
    content: '';
    display: inline-block;
    width: 4px;
    height: 4px;
    margin-right: 8px;
    vertical-align: middle;
    background: var(--text);
    border-radius: 50%;
  }

  .error {
    color: var(--text);
  }

  .record {
    color: var(--text);
  }

  .record i {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--dim);
  }

  .active i {
    background: var(--accent);
    animation: pulse 1.6s steps(2, jump-none) infinite;
  }

  .window {
    display: flex;
  }

  @keyframes drop {
    from {
      opacity: 0;
      transform: translateY(-14px);
    }
  }

  @keyframes pulse {
    to {
      opacity: 0;
    }
  }
</style>
