<script lang="ts">
  import { onDestroy } from 'svelte'
  import { api } from './api'
  import { app } from './state.svelte'
  import Modal from './ui/Modal.svelte'

  const stays = $derived(app.settings?.general.closeToTray)
  const cancel = () => (app.askClose = false)

  onDestroy(cancel)
</script>

<Modal title="you are still live" onclose={cancel}>
  <p>{stays ? 'closing the window does not end the stream. it goes on from the tray.' : 'closing sawthat ends the stream.'}</p>
  <div class="actions">
    {#if stays}
      <button class="button" onclick={() => api.closeMain(false)}>close and stay live</button>
    {:else}
      <button class="button" onclick={cancel}>cancel</button>
    {/if}
    <button class="button solid" onclick={() => api.closeMain(true)}>end stream</button>
  </div>
</Modal>

<style>
  p {
    color: var(--mid);
  }
</style>
