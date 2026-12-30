<script lang="ts">
  import { api, type Channel, type Platform } from '../api'
  import { canSignIn, platforms } from '../services'
  import { app, attempt, loadLogins, saveSettings } from '../state.svelte'
  import Hotkey from '../ui/Hotkey.svelte'
  import Icon from '../ui/Icon.svelte'
  import Select from '../ui/Select.svelte'
  import Slider from '../ui/Slider.svelte'
  import Toggle from '../ui/Toggle.svelte'
  import { tooltip } from '../ui/tooltip'
  import Arrange from './Arrange.svelte'
  import AudioTracks from './AudioTracks.svelte'
  import CaptureOptions from './CaptureOptions.svelte'
  import ChannelDialog from './ChannelDialog.svelte'
  import InfoFields from './InfoFields.svelte'
  import Row from './Row.svelte'

  const streaming = $derived(app.settings!.streaming)
  const status = $derived(app.status)
  let keys = $state<string[]>([])
  let addresses = $state<string[]>([])
  let editing = $state<Channel | null>(null)
  let arranging = $state(false)

  const chat = $derived(app.settings!.chat)
  const signedIn = $derived(streaming.channels.filter((c) => c.login).map((c) => c.platform))
  const elements = $derived(streaming.scenes.wide.length + streaming.scenes.tall.length)

  const refresh = async () => ([keys, addresses] = await Promise.all([api.streamKeys(), api.chatAddresses()]))
  refresh()
  loadLogins()

  const options = Object.entries(platforms).map(([value, { name }]) => ({ value: value as Platform | null, label: name }))

  function add(platform: Platform | null) {
    if (!platform) return
    const { name, server } = platforms[platform]
    const login = canSignIn(platform) && app.logins.some((l) => l.platform === platform && l.available)
    editing = { id: crypto.randomUUID(), platform, name, server, enabled: true, login, chatName: '', info: null, picture: null }
  }

  function save(channel: Channel) {
    const at = streaming.channels.findIndex((c) => c.id === channel.id)
    if (at < 0) streaming.channels.push(channel)
    else streaming.channels[at] = channel
    editing = null
    saveSettings()
    refresh()
    keys.push(channel.id)
  }

  function remove(channel: Channel) {
    streaming.channels = streaming.channels.filter((c) => c.id !== channel.id)
    saveSettings()
  }

  function describe(channel: Channel) {
    const outlet = status?.outlets.find((o) => o.id === channel.id)
    if (!outlet && channel.login) {
      const name = app.logins.find((l) => l.platform === channel.platform)?.name
      return name ? `signed in as ${name}` : 'not signed in, edit it to sign in'
    }
    if (!outlet) return keys.includes(channel.id) ? channel.server : 'needs a stream key'
    if (outlet.phase === 'connecting') return 'connecting'
    if (outlet.phase === 'retrying') return `${outlet.error}, trying again`
    const dropped = outlet.dropped ? `, ${outlet.dropped} frames dropped` : ''
    return `live at ${(outlet.kbps / 1000).toFixed(1)} mbps${dropped}`
  }
</script>

<h1>
  streaming
  <button class={['button', { solid: !status?.streaming }]} disabled={!status?.streaming && !streaming.channels.some((c) => c.enabled)} onclick={() => api.toggleStream()}>{status?.streaming ? 'end stream' : 'go live'}</button>
</h1>
<p>goes live on every platform that is turned on, all at the same time. titles and things on the picture change while you are live, everything else the next time.</p>

{#if streaming.channels.length}
  <div class="panel channels">
    {#each streaming.channels as channel (channel.id)}
      <Row label={channel.name} hint={describe(channel)}>
        <button class="button" onclick={() => (editing = $state.snapshot(channel))}>edit</button>
        <button class="icon-button" {@attach tooltip('remove')} onclick={() => remove(channel)}><Icon name="close" size={14} /></button>
        <Toggle label="stream to {channel.name}" bind:checked={channel.enabled} onchange={saveSettings} />
      </Row>
    {/each}
  </div>
{/if}
{#if streaming.channels.length < 10}
  <div class="add">
    <Select label="add a platform" value={null as Platform | null} {options} onchange={add}>
      {#snippet trigger()}<span class="button"><Icon name="plus" size={14} />add a platform</span>{/snippet}
    </Select>
  </div>
{/if}

{#if signedIn.length}
  <h2>title and game</h2>
  <div class="panel"><InfoFields info={streaming.info} platforms={signedIn} onchange={saveSettings} /></div>
{/if}

<h2>picture</h2>
<div class="panel">
  <Row label="shape" hint={streaming.tall ? 'the middle of the game, for tiktok and instagram' : undefined}>
    <Select
      label="shape"
      width="180px"
      bind:value={() => (streaming.tall ? 'tall' : 'wide'), (v) => (streaming.tall = v === 'tall')}
      onchange={saveSettings}
      options={[
        { value: 'wide', label: 'wide, 16:9' },
        { value: 'tall', label: 'tall, 9:16' },
      ]}
    />
  </Row>
  <Row label="on the picture" hint={elements ? `${elements} added` : 'your webcam, the chat, text and images'}><button class="button" onclick={() => (arranging = true)}>arrange</button></Row>
</div>

<h2>chat</h2>
<div class="panel">
  <Row label="all chats in one window" hint="viewers do not see it, and neither do your recordings"><button class="button" onclick={() => attempt(api.showChat(false))}>open</button></Row>
  <Row label="lay it over the game" hint="stays on top and lets clicks through. the game has to run borderless or windowed">
    <Hotkey label="lay the chat over the game" bind:value={chat.overlayKey} onchange={saveSettings} />
    <button class="button" onclick={() => attempt(api.showChat(true))}>show</button>
  </Row>
  <Row label="open it when going live"><Toggle label="open the chat when going live" bind:checked={chat.openWithStream} onchange={saveSettings} /></Row>
  <Row label="text size">
    <div class="slider"><Slider label="text size" min={10} max={28} step={1} reset={14} bind:value={chat.textSize} text="{chat.textSize} px" onchange={saveSettings} /></div>
    <span class="mono value">{chat.textSize} px</span>
  </Row>
  <Row label="background over the game">
    <div class="slider"><Slider label="background over the game" step={0.05} reset={0.4} bind:value={chat.shade} text="{Math.round(chat.shade * 100)}%" onchange={saveSettings} /></div>
    <span class="mono value">{Math.round(chat.shade * 100)}%</span>
  </Row>
</div>

<h2>hotkeys</h2>
<div class="panel">
  <Row label="go live or end stream"><Hotkey label="go live or end stream" bind:value={streaming.startKey} onchange={saveSettings} /></Row>
</div>
<CaptureOptions live bind:capture={streaming.capture} />
<AudioTracks mixed bind:audio={streaming.audio} other={app.settings!.recording.audio} otherName="recording" />

{#if editing}
  <ChannelDialog
    channel={editing}
    hasKey={keys.includes(editing.id)}
    hasAddress={addresses.includes(editing.id)}
    onsave={save}
    onclose={() => {
      editing = null
      refresh()
    }}
  />
{/if}

{#if arranging}<Arrange tall={streaming.tall} onclose={() => (arranging = false)} />{/if}

<style>
  .slider {
    display: flex;
    width: 180px;
  }

  .value {
    width: 48px;
    text-align: right;
    color: var(--dim);
  }

  .channels {
    margin-top: 18px;
  }

  .channels :global(small) {
    overflow-wrap: anywhere;
  }

  .add {
    margin-top: 12px;
  }

  .add .button {
    color: var(--text);
  }
</style>
