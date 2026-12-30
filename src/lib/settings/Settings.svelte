<script lang="ts" module>
  type Section = 'general' | 'recording' | 'clipping' | 'streaming' | 'uploads' | 'games'
  let last: Section = 'general'
</script>

<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog'
  import { clock } from '../format'
  import { app, saveSettings } from '../state.svelte'
  import Hotkey from '../ui/Hotkey.svelte'
  import Select from '../ui/Select.svelte'
  import Slider from '../ui/Slider.svelte'
  import Toggle from '../ui/Toggle.svelte'
  import AudioTracks from './AudioTracks.svelte'
  import CaptureOptions from './CaptureOptions.svelte'
  import Games from './Games.svelte'
  import Links from './Links.svelte'
  import Notifications from './Notifications.svelte'
  import { keeps, starts } from './options'
  import Row from './Row.svelte'
  import Shortcuts from './Shortcuts.svelte'
  import Streaming from './Streaming.svelte'
  import Updates from './Updates.svelte'
  import Uploads from './Uploads.svelte'

  let section = $state<Section>(last)
  $effect(() => {
    last = section
  })

  const settings = $derived(app.settings!)
  const clipStarts = starts.filter((s) => s.value !== 'off')
  const lengths = [10, 15, 20, 30, 45, 60, 90, 120, 180, 240, 300, 600, 900, 1200]
  const lengthIndex = $derived(lengths.findIndex((l) => l >= settings.clipping.length))
  const memory = $derived(Math.round((settings.clipping.capture.bitrate * (settings.clipping.length + 2)) / 8))

  async function chooseFolder() {
    const folder = await open({ directory: true, defaultPath: settings.general.folder })
    if (!folder) return
    settings.general.folder = folder
    saveSettings()
  }
</script>

<div class="settings">
  <aside>
    {#each ['general', 'recording', 'clipping', 'streaming', 'uploads', 'games'] as const as name}
      <button class={['side-item', { on: section === name }]} aria-current={section === name ? 'page' : undefined} onclick={() => (section = name)}>{name}</button>
    {/each}
    <Links />
  </aside>

  {#key section}
    <div class="scroll">
      <div class="page">
        {#if section === 'general'}
          <h1>general</h1>
          <div class="panel">
            <Row label="folder" hint={settings.general.folder}><button class="button" onclick={chooseFolder}>change</button></Row>
            <Row label="start with windows"><Toggle label="start with windows" bind:checked={settings.general.startWithWindows} onchange={saveSettings} /></Row>
            <Row label="start in the tray" hint="when windows starts sawthat" off={!settings.general.startWithWindows}>
              <Toggle label="start in the tray" disabled={!settings.general.startWithWindows} bind:checked={settings.general.startHidden} onchange={saveSettings} />
            </Row>
            <Row label="keep running when closed" hint="capture and hotkeys keep working from the tray"><Toggle label="keep running when closed" bind:checked={settings.general.closeToTray} onchange={saveSettings} /></Row>
            <Shortcuts />
            <Updates />
          </div>
          <Notifications bind:general={settings.general} />
          <p class="credit">&copy; 2026 noah. free software under the gnu gpl v3.0, with no warranty.</p>
        {:else if section === 'recording'}
          <h1>recording <Toggle label="recording" bind:checked={settings.recording.enabled} onchange={saveSettings} /></h1>
          <div class="panel">
            <Row label="start on" hint={starts.find((s) => s.value === settings.recording.autoStart)?.about}>
              <Select label="start on" width="180px" bind:value={settings.recording.autoStart} options={starts} onchange={saveSettings} />
            </Row>
            <Row label="keep" hint={settings.recording.keep === 'full' ? undefined : 'the rest is removed when the session ends'}>
              <Select label="keep" width="180px" bind:value={settings.recording.keep} options={keeps} onchange={saveSettings} />
            </Row>
          </div>
          <h2>hotkeys</h2>
          <div class="panel">
            <Row label="start or stop"><Hotkey label="start or stop" bind:value={settings.recording.startKey} onchange={saveSettings} /></Row>
            <Row label="turn recording on or off"><Hotkey label="turn recording on or off" bind:value={settings.recording.toggleKey} onchange={saveSettings} /></Row>
          </div>
          <CaptureOptions bind:capture={settings.recording.capture} />
          <AudioTracks bind:audio={settings.recording.audio} other={settings.clipping.audio} otherName="clipping" />
        {:else if section === 'clipping'}
          <h1>clipping <Toggle label="clipping" bind:checked={settings.clipping.enabled} onchange={saveSettings} /></h1>
          <div class="panel">
            <Row label="length" hint="how much is kept when you save a clip">
              <div class="length">
                <Slider label="length" bind:value={() => (lengthIndex < 0 ? lengths.length - 1 : lengthIndex), (i) => (settings.clipping.length = lengths[i])} max={lengths.length - 1} step={1} text={clock(settings.clipping.length)} onchange={saveSettings} />
              </div>
              <span class="mono">{clock(settings.clipping.length)}</span>
            </Row>
            <Row label="start on" hint={starts.find((s) => s.value === settings.clipping.autoStart)?.about}>
              <Select label="start on" width="180px" bind:value={settings.clipping.autoStart} options={clipStarts} onchange={saveSettings} />
            </Row>
            <Row label="hold in" hint="up to {memory >= 1000 ? `${(memory / 1000).toFixed(1)} gb` : `${memory} mb`} while clipping is active">
              <Select
                label="hold in"
                width="180px"
                bind:value={() => (settings.clipping.onDisk ? 'disk' : 'memory'), (v) => (settings.clipping.onDisk = v === 'disk')}
                options={[
                  { value: 'memory', label: 'memory' },
                  { value: 'disk', label: 'disk' },
                ]}
                onchange={saveSettings}
              />
            </Row>
          </div>
          <h2>hotkeys</h2>
          <div class="panel">
            <Row label="save clip"><Hotkey label="save clip" bind:value={settings.clipping.saveKey} onchange={saveSettings} /></Row>
            <Row label="turn clipping on or off"><Hotkey label="turn clipping on or off" bind:value={settings.clipping.toggleKey} onchange={saveSettings} /></Row>
          </div>
          <CaptureOptions bind:capture={settings.clipping.capture} />
          <AudioTracks bind:audio={settings.clipping.audio} other={settings.recording.audio} otherName="recording" />
        {:else if section === 'streaming'}
          <Streaming />
        {:else if section === 'uploads'}
          <Uploads />
        {:else}
          <Games />
        {/if}
      </div>
    </div>
  {/key}
</div>

<style>
  .settings {
    display: flex;
    flex: 1;
    min-height: 0;
    animation: fade 0.5s var(--ease);
  }

  aside {
    display: flex;
    flex-direction: column;
    width: 212px;
    padding: 8px 0 0 14px;
    flex: none;
  }

  aside > :global(footer) {
    margin-top: auto;
  }

  .scroll {
    flex: 1;
    overflow-y: auto;
    animation: fade 0.5s var(--ease);
  }

  .page {
    max-width: 800px;
    padding: 8px 40px 72px;
  }

  .page :global(h1),
  .page :global(h2) {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-weight: 600;
    letter-spacing: -0.025em;
  }

  .page :global(h1) {
    min-height: 30px;
    margin-bottom: 16px;
    font-size: 26px;
    line-height: 1.2;
  }

  .page :global(h2) {
    margin: 34px 0 10px;
    font-size: 16px;
    letter-spacing: -0.01em;
  }

  .page :global(p) {
    color: var(--mid);
  }

  .page .credit {
    margin-top: 16px;
    font-size: 12.5px;
    color: var(--dim);
  }

  .length {
    display: flex;
    width: 200px;
  }

  .length + span {
    width: 42px;
    text-align: right;
    color: var(--dim);
  }

  @media (max-width: 1100px) {
    .page {
      padding: 8px 22px 72px;
    }
  }
</style>
