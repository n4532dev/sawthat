<script lang="ts">
  import { api, type Account, type Service, type Upload } from '../api'
  import { serviceName } from '../services'
  import { app, attempt, connected, loadAccounts, saveSettings, uploadTarget } from '../state.svelte'
  import Icon from '../ui/Icon.svelte'
  import Select from '../ui/Select.svelte'
  import Toggle from '../ui/Toggle.svelte'
  import { tooltip } from '../ui/tooltip'
  import ConnectDialog from './ConnectDialog.svelte'
  import Row from './Row.svelte'

  const uploading = $derived(app.settings!.uploading)
  const services = $derived(connected())
  const target = $derived(uploadTarget())
  const automatic = $derived(uploading.clips || uploading.recordings || uploading.exports)
  let connecting = $state<Service | null>(null)

  loadAccounts()

  async function done() {
    const service = connecting!
    connecting = null
    await loadAccounts()
    if (!uploading.to || !services.includes(uploading.to)) {
      uploading.to = service
      saveSettings()
    }
  }

  async function disconnect(service: Service) {
    if (!(await attempt(api.disconnect(service)))) return
    await loadAccounts()
    if (uploading.to === service) {
      uploading.to = services[0] ?? null
      saveSettings()
    }
  }

  function describe({ connected, available, detail }: Account) {
    if (connected) return detail || 'connected'
    return available ? undefined : 'not set up in this build, the readme explains how'
  }

  function progress({ state, progress, error, service }: Upload) {
    if (state === 'uploading') return `${Math.round(progress * 100)}% to ${serviceName[service]}`
    return error ?? `waiting for ${serviceName[service]}`
  }
</script>

<h1>uploads</h1>
<p>upload a video with the button on it in the library, or let it happen on its own.</p>

<div class="panel accounts">
  {#each app.accounts as account (account.service)}
    <Row label={serviceName[account.service]} hint={describe(account)} off={!account.available}>
      {#if account.connected}
        <button class="button" aria-label="disconnect {serviceName[account.service]}" onclick={() => disconnect(account.service)}>disconnect</button>
      {:else}
        <button class="button" disabled={!account.available} aria-label="connect {serviceName[account.service]}" onclick={() => (connecting = account.service)}>connect</button>
      {/if}
    </Row>
  {/each}
</div>

{#if target}
  <h2>options</h2>
  <div class="panel">
    <Row label="upload to">
      <Select label="upload to" width="180px" bind:value={() => target, (to) => (uploading.to = to)} onchange={saveSettings} options={services.map((s) => ({ value: s, label: serviceName[s] }))} />
    </Row>
    <Row label="delete from this pc after upload" hint="moves the video to the recycle bin once the whole file has arrived">
      <Toggle label="delete from this pc after upload" bind:checked={uploading.deleteAfter} onchange={saveSettings} />
    </Row>
  </div>
  <h2>automatic</h2>
  <div class="panel">
    <Row label="new clips"><Toggle label="upload new clips" bind:checked={uploading.clips} onchange={saveSettings} /></Row>
    <Row label="new recordings"><Toggle label="upload new recordings" bind:checked={uploading.recordings} onchange={saveSettings} /></Row>
    <Row label="new exports"><Toggle label="upload new exports" bind:checked={uploading.exports} onchange={saveSettings} /></Row>
    <Row label="wait until the game is closed" hint="keeps your connection free while you play. a stream always goes first" off={!automatic}>
      <Toggle label="wait until the game is closed" disabled={!automatic} bind:checked={uploading.waitForGame} onchange={saveSettings} />
    </Row>
  </div>
{/if}

{#if app.uploads.length}
  <h2>queue</h2>
  <div class="panel">
    {#each app.uploads as job (job.id)}
      <Row label={job.title} hint={progress(job)}>
        {#if job.state !== 'uploading'}<button class="button" onclick={() => attempt(api.retryUpload(job.id))}>{job.state === 'failed' ? 'try again' : 'upload now'}</button>{/if}
        <button class="icon-button" {@attach tooltip(job.state === 'uploading' ? 'cancel' : 'remove')} onclick={() => attempt(api.cancelUpload(job.id))}><Icon name="close" size={14} /></button>
      </Row>
    {/each}
  </div>
{/if}

{#if connecting}<ConnectDialog service={connecting} onconnected={done} onclose={() => (connecting = null)} />{/if}

<style>
  .accounts {
    margin-top: 18px;
  }
</style>
