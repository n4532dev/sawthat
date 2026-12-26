<script lang="ts">
  import { getVersion } from '@tauri-apps/api/app'
  import { app, attempt, checkUpdate, installUpdate, notify } from '../state.svelte'
  import Row from './Row.svelte'

  let version = $state('')
  let checking = $state(false)

  getVersion().then((v) => (version = v))

  async function check() {
    checking = true
    const checked = await attempt(checkUpdate())
    checking = false
    if (checked && !app.update) notify('sawthat is up to date')
  }
</script>

<Row label="version {version}" hint={app.update ? `${app.update.version} is ready to install` : undefined}>
  {#if app.update}
    <button class="button solid" disabled={app.updating !== null} onclick={installUpdate}>update now</button>
  {:else}
    <button class="button" disabled={checking} onclick={check}>{checking ? 'checking' : 'check for updates'}</button>
  {/if}
</Row>
