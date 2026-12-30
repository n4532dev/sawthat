<script lang="ts">
  import { getCurrentWindow } from '@tauri-apps/api/window'
  import { api, type Status } from './api'

  const win = getCurrentWindow()
  let status = $state<Status>()
  let menu = $state<HTMLElement>()
  api.status().then((s) => (status = s))

  const act = (run: () => unknown) => async () => {
    await run()
    win.close()
  }

  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') return win.close()
    const by = { ArrowDown: 1, ArrowUp: -1 }[e.key]
    if (!by || !menu) return
    const buttons = [...menu.querySelectorAll('button')]
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement)
    buttons[(at + by + buttons.length + (at < 0 && by < 0 ? 1 : 0)) % buttons.length].focus()
  }
</script>

<svelte:window onkeydown={key} />

{#if status}
  <div class="popup" role="menu" bind:this={menu}>
    <button role="menuitem" onclick={act(api.openWindow)}>open sawthat</button>
    <button role="menuitem" onclick={act(api.toggleRecording)}>{status.recording ? 'stop recording' : 'start recording'}</button>
    <button role="menuitem" onclick={act(api.saveClip)}>save clip</button>
    <button role="menuitem" onclick={act(api.toggleStream)}>{status.streaming ? 'end stream' : 'go live'}</button>
    <button role="menuitem" onclick={act(() => api.showChat(false))}>open chat</button>
    <hr />
    <button role="menuitem" onclick={act(api.quit)}>quit</button>
  </div>
{/if}

<style>
  .popup {
    height: 100%;
    box-shadow: none;
  }

  button {
    display: block;
    width: 100%;
    height: 28px;
    padding: 0 10px;
    text-align: left;
  }

  button:hover,
  button:focus-visible {
    background: var(--hover);
    outline: 0;
  }
</style>
