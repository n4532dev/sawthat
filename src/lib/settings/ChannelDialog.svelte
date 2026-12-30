<script lang="ts">
  import { untrack } from 'svelte'
  import { api, type Channel } from '../api'
  import { platforms } from '../services'
  import { attempt } from '../state.svelte'
  import Modal from '../ui/Modal.svelte'

  let { channel, hasKey, onsave, onclose }: { channel: Channel; hasKey: boolean; onsave: (channel: Channel) => void; onclose: () => void } = $props()

  let name = $state(untrack(() => channel.name))
  let server = $state(untrack(() => channel.server))
  let key = $state('')

  const about = $derived(platforms[channel.platform])
  const complete = $derived(/^rtmps?:\/\/[^/\s]+\/\S+$/.test(server.trim()) && (hasKey || !!key.trim()))

  async function save() {
    if (!complete) return
    if (key.trim() && !(await attempt(api.setStreamKey(channel.id, key)))) return
    onsave({ ...channel, name: name.trim() || about.name, server: server.trim() })
  }
</script>

<Modal title={about.name} {onclose}>
  <form
    onsubmit={(e) => {
      e.preventDefault()
      save()
    }}
  >
    <p>{about.about}</p>
    <label>name <input class="field" bind:value={name} maxlength="40" spellcheck="false" /></label>
    <label>server <input class="field exact" bind:value={server} placeholder="rtmps://" spellcheck="false" autocomplete="off" /></label>
    <label>stream key <input class="field exact" data-autofocus type="password" bind:value={key} placeholder={hasKey ? 'saved, type to replace it' : ''} autocomplete="off" /></label>
    <footer>
      {#if channel.platform !== 'custom'}<button type="button" class="link" onclick={() => attempt(api.openStreamPage(channel.platform))}>get your key</button>{/if}
      <button type="button" class="button" onclick={onclose}>cancel</button>
      <button class="button solid" disabled={!complete}>save</button>
    </footer>
  </form>
</Modal>

<style>
  p {
    margin-bottom: 12px;
    color: var(--mid);
  }

  label {
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 42px;
    color: var(--mid);
  }

  input {
    width: 260px;
    color: var(--text);
  }

  .exact:not(:placeholder-shown) {
    text-transform: none;
  }

  footer {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 20px;
  }

  .link {
    margin-right: auto;
  }
</style>
