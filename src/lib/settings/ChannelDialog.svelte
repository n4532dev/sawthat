<script lang="ts">
  import { untrack } from 'svelte'
  import { api, type Channel } from '../api'
  import { canSignIn, platforms } from '../services'
  import { app, attempt, connected, loadAccounts, loadLogins, notify } from '../state.svelte'
  import Modal from '../ui/Modal.svelte'
  import Toggle from '../ui/Toggle.svelte'
  import InfoFields from './InfoFields.svelte'
  import PictureFields from './PictureFields.svelte'
  import Row from './Row.svelte'

  interface Props {
    channel: Channel
    hasKey: boolean
    hasAddress: boolean
    onsave: (channel: Channel) => void
    onclose: () => void
  }
  let { channel, hasKey, hasAddress, onsave, onclose }: Props = $props()

  const streaming = $derived(app.settings!.streaming)
  const draft = $state(untrack(() => $state.snapshot(channel) as Channel))
  let key = $state('')
  let address = $state('')
  let signingIn = $state(false)
  let signingOut = $state(false)
  let error = $state('')
  let closed = false

  const about = $derived(platforms[draft.platform])
  const login = $derived(app.logins.find((l) => l.platform === draft.platform))
  const complete = $derived(draft.login ? !!login?.name : /^rtmps?:\/\/[^/\s]+\/\S+$/.test(draft.server.trim()) && (hasKey || !!key.trim()))

  async function signIn() {
    signingIn = true
    error = ''
    try {
      await api.connectPlatform(draft.platform)
    } catch (e) {
      if (!closed) error = String(e)
    }
    await loadLogins()
    signingIn = false
  }

  async function signOut() {
    const hadDrive = connected().includes('google')
    signingOut = true
    await attempt(api.disconnectPlatform(draft.platform))
    await Promise.all([loadLogins(), loadAccounts()])
    signingOut = false
    if (hadDrive && !connected().includes('google')) notify('google drive was signed out as well, it used the same account')
  }

  function close() {
    closed = true
    if (signingIn) api.cancelPlatform()
    onclose()
  }

  async function save() {
    if (!complete) return
    if (!draft.login && key.trim() && !(await attempt(api.setStreamKey(draft.id, key)))) return
    if (address.trim() && !(await attempt(api.setChatAddress(draft.id, address)))) return
    onsave({ ...$state.snapshot(draft), name: draft.name.trim() || about.name, server: draft.server.trim() || about.server })
  }

  const ownInfo = (on: boolean) => (draft.info = on ? $state.snapshot(streaming.info) : null)
  const ownPicture = (on: boolean) => {
    const { height, fps, bitrate } = streaming.capture
    draft.picture = on ? { tall: draft.platform === 'tiktok' || draft.platform === 'instagram' || streaming.tall, height, fps, bitrate } : null
  }
</script>

<Modal title={about.name} onclose={close}>
  <form
    onsubmit={(e) => {
      e.preventDefault()
      save()
    }}
  >
    {#if canSignIn(draft.platform)}
      <div class="account">
        {#if draft.login}
          {#if login?.name}
            <span>signed in as <b>{login.name}</b></span>
            <button type="button" class="button" disabled={signingOut} onclick={signOut}>sign out</button>
          {:else if signingIn}
            <span>finish signing in in your browser</span>
          {:else}
            <span>{login?.available ? 'no stream key needed' : 'sign in is not set up in this build, the readme explains how'}</span>
            <button type="button" class="button solid" data-autofocus disabled={!login?.available} onclick={signIn}>sign in</button>
          {/if}
        {:else}
          <span>{about.about}</span>
        {/if}
      </div>
      {#if error}<p class="error">{error}</p>{/if}
      {#if draft.platform === 'youtube' && draft.login}
        {#if login?.name && connected().includes('google')}<p class="note">signing out also signs out google drive if it uses the same account.</p>{/if}
        <p class="note">
          by using this you agree to the <button type="button" class="link" onclick={() => attempt(api.openLink('youtubeTerms'))}>youtube terms of service</button>. what sawthat does with your account is on the
          <button type="button" class="link" onclick={() => attempt(api.openLink('privacy'))}>privacy page</button>.
        </p>
      {/if}
      <button type="button" class="link switch" disabled={signingIn} onclick={() => (draft.login = !draft.login)}>{draft.login ? 'use a stream key instead' : 'sign in instead, for titles and chat'}</button>
    {:else}
      <p>{about.about}</p>
      {#if about.note}<p class="note">{about.note}</p>{/if}
    {/if}

    <label>name <input class="field" bind:value={draft.name} maxlength="40" spellcheck="false" /></label>
    {#if !draft.login}
      <label>server <input class="field exact" bind:value={draft.server} placeholder="rtmps://" spellcheck="false" autocomplete="off" /></label>
      <label>stream key <input class="field exact" data-autofocus type="password" bind:value={key} placeholder={hasKey ? 'saved, type to replace it' : ''} autocomplete="off" /></label>
    {/if}
    {#if draft.platform === 'kick'}
      <label>channel name <input class="field exact" bind:value={draft.chatName} placeholder="for the chat" spellcheck="false" autocomplete="off" /></label>
    {:else if draft.platform === 'rumble'}
      <label>chat address <input class="field exact" type="password" bind:value={address} placeholder={hasAddress ? 'saved, type to replace it' : 'live stream api address'} autocomplete="off" /></label>
    {/if}

    <div class="panel">
      {#if draft.login}
        <Row label={draft.platform === 'twitch' ? 'its own title and game' : 'its own title'}><Toggle label="its own title" bind:checked={() => !!draft.info, ownInfo} /></Row>
        {#if draft.info}<InfoFields info={draft.info} platforms={[draft.platform]} onchange={() => {}} />{/if}
      {/if}
      <Row label="its own picture" hint={draft.picture ? 'every different picture costs some performance' : undefined}><Toggle label="its own picture" bind:checked={() => !!draft.picture, ownPicture} /></Row>
      {#if draft.picture}<PictureFields picture={draft.picture} />{/if}
    </div>

    <footer>
      {#if draft.platform !== 'custom' && !draft.login}<button type="button" class="link" onclick={() => attempt(api.openStreamPage(draft.platform))}>get your key</button>{/if}
      <button type="button" class="button" onclick={close}>cancel</button>
      <button class="button solid" disabled={!complete}>save</button>
    </footer>
  </form>
</Modal>

<style>
  p {
    margin-bottom: 12px;
    color: var(--mid);
  }

  .note {
    font-size: 12.5px;
    color: var(--dim);
  }

  .note .link {
    padding: 0;
    font: inherit;
    color: var(--mid);
    text-decoration: underline;
    text-underline-offset: 2px;
  }

  .note .link:hover,
  .note .link:focus-visible {
    color: var(--text);
  }

  .error {
    margin: 8px 0 0;
    color: var(--text);
    user-select: text;
  }

  .account {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    min-height: 42px;
    color: var(--mid);
  }

  .account b {
    font-weight: 500;
    color: var(--text);
    text-transform: none;
  }

  .switch {
    margin: 4px 0 12px;
  }

  label {
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 42px;
    color: var(--mid);
  }

  label .field {
    width: 260px;
    color: var(--text);
  }

  .exact:not(:placeholder-shown) {
    text-transform: none;
  }

  .panel {
    --field: 200px;
    margin-top: 14px;
  }

  .panel :global(.row) {
    gap: 14px;
    padding: 9px 12px;
  }

  footer {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 20px;
  }

  footer .link {
    margin-right: auto;
  }
</style>
