<script lang="ts">
  import { app, installUpdate, postponeUpdate } from './state.svelte'
  import Modal from './ui/Modal.svelte'

  const busy = $derived(app.updating !== null)
  const percent = $derived(app.updating ?? 0)

  function later() {
    if (!busy) postponeUpdate()
  }
</script>

<Modal title={busy ? 'updating sawthat' : 'an update is ready'} onclose={later}>
  {#if busy}
    <p>{percent < 100 ? 'downloading the new version' : 'installing, sawthat opens again by itself'}</p>
    <div class="progress" role="progressbar" aria-label="update progress" aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent}>
      <i style:transform="scaleX({percent / 100})"></i>
    </div>
  {:else}
    <p>sawthat {app.update?.version} can be installed now. it closes, updates and opens again by itself. a running recording is saved first.</p>
    <div class="actions">
      <button class="button" onclick={later}>later</button>
      <button class="button solid" data-autofocus onclick={installUpdate}>update now</button>
    </div>
  {/if}
</Modal>

<style>
  p {
    color: var(--mid);
  }

  .progress {
    height: 4px;
    margin-top: 20px;
    background: var(--line-strong);
    border-radius: 2px;
    overflow: hidden;
  }

  i {
    display: block;
    height: 100%;
    background: var(--accent);
    transform-origin: left;
    transition: transform 0.25s var(--ease);
  }
</style>
