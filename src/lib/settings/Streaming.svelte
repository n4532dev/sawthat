<script lang="ts">
  import { api, type Channel, type Platform } from '../api'
  import { platforms } from '../services'
  import { app, saveSettings } from '../state.svelte'
  import Hotkey from '../ui/Hotkey.svelte'
  import Icon from '../ui/Icon.svelte'
  import Select from '../ui/Select.svelte'
  import Toggle from '../ui/Toggle.svelte'
  import { tooltip } from '../ui/tooltip'
  import AudioTracks from './AudioTracks.svelte'
  import CaptureOptions from './CaptureOptions.svelte'
  import ChannelDialog from './ChannelDialog.svelte'
  import Row from './Row.svelte'

  const streaming = $derived(app.settings!.streaming)
  const status = $derived(app.status)
  let keys = $state<string[]>([])
  let editing = $state<Channel | null>(null)

  const refresh = () => api.streamKeys().then((found) => (keys = found))
  refresh()

  const options = Object.entries(platforms).map(([value, { name }]) => ({ value: value as Platform | null, label: name }))

  function add(platform: Platform | null) {
    if (!platform) return
    const { name, server } = platforms[platform]
    editing = { id: crypto.randomUUID(), platform, name, server, enabled: true }
  }

  function save(channel: Channel) {
    const at = streaming.channels.findIndex((c) => c.id === channel.id)
    if (at < 0) streaming.channels.push(channel)
    else streaming.channels[at] = channel
    keys.push(channel.id)
    editing = null
    saveSettings()
  }

  function remove(channel: Channel) {
    streaming.channels = streaming.channels.filter((c) => c.id !== channel.id)
    saveSettings()
  }

  function describe(channel: Channel) {
    const outlet = status?.outlets.find((o) => o.id === channel.id)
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
<p>goes live on every platform that is turned on, all at the same time. changes count from the next time you go live.</p>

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
    onsave={save}
    onclose={() => {
      editing = null
      refresh()
    }}
  />
{/if}

<style>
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
