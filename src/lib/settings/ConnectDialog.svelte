<script lang="ts">
  import { untrack } from 'svelte'
  import { api, type Service } from '../api'
  import { serviceName } from '../services'
  import Modal from '../ui/Modal.svelte'

  let { service, onconnected, onclose }: { service: Service; onconnected: () => void; onclose: () => void } = $props()

  const forms: Partial<Record<Service, { about: string; fields: { id: string; label: string; hint?: string; secret?: boolean; optional?: boolean }[] }>> = {
    webdav: {
      about: 'works with nextcloud, owncloud, most nas boxes and others. use an app password if your server has them',
      fields: [
        { id: 'url', label: 'address', hint: 'https://' },
        { id: 'user', label: 'user name' },
        { id: 'password', label: 'password', secret: true },
      ],
    },
    s3: {
      about: 'works with amazon s3, cloudflare r2, backblaze b2, wasabi and others',
      fields: [
        { id: 'endpoint', label: 'endpoint', hint: 'https://' },
        { id: 'region', label: 'region', hint: 'auto', optional: true },
        { id: 'bucket', label: 'bucket' },
        { id: 'keyId', label: 'key id' },
        { id: 'secret', label: 'secret', secret: true },
      ],
    },
  }
  const form = untrack(() => forms[service])
  let values = $state<Record<string, string>>(Object.fromEntries(form?.fields.map((f) => [f.id, '']) ?? []))
  let busy = $state(false)
  let error = $state('')
  let closed = false

  const complete = $derived(!form || form.fields.every((f) => f.optional || values[f.id].trim()))

  async function connect() {
    busy = true
    error = ''
    try {
      await api.connect(service, $state.snapshot(values))
      if (!closed) onconnected()
    } catch (e) {
      error = String(e)
    }
    busy = false
  }

  function close() {
    closed = true
    if (!form) api.cancelConnect()
    onclose()
  }

  if (!form) connect()
</script>

<Modal title="connect {serviceName[service]}" onclose={close}>
  <form
    onsubmit={(e) => {
      e.preventDefault()
      if (complete && !busy) connect()
    }}
  >
    {#if form}
      <p>{form.about}</p>
      {#each form.fields as field, i (field.id)}
        <label>
          {field.label}
          <input class="field" data-autofocus={i === 0 || undefined} type={field.secret ? 'password' : 'text'} bind:value={values[field.id]} placeholder={field.hint ?? ''} spellcheck="false" autocomplete="off" />
        </label>
      {/each}
    {:else if busy}
      <p>finish signing in in your browser. sawthat can only see the files it uploads itself.</p>
    {/if}
    {#if error}<p class="error">{error}</p>{/if}
    <div class="actions">
      <button type="button" class="button" onclick={close}>cancel</button>
      {#if form || !busy}<button class="button solid" disabled={!complete || busy}>{busy ? 'checking' : form ? 'connect' : 'try again'}</button>{/if}
    </div>
  </form>
</Modal>

<style>
  p {
    margin-bottom: 12px;
    color: var(--mid);
  }

  .error {
    margin: 12px 0 0;
    color: var(--text);
    user-select: text;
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

  input:not(:placeholder-shown) {
    text-transform: none;
  }
</style>
