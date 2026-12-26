<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog'
  import { api, type Settings, type Sound } from '../api'
  import { attempt, saveSettings } from '../state.svelte'
  import Icon from '../ui/Icon.svelte'
  import Slider from '../ui/Slider.svelte'
  import Toggle from '../ui/Toggle.svelte'
  import { tooltip } from '../ui/tooltip'
  import Row from './Row.svelte'

  let { general = $bindable() }: { general: Settings['general'] } = $props()

  const sounds: { id: Sound; label: string }[] = [
    { id: 'saved', label: 'clip saved' },
    { id: 'on', label: 'started or turned on' },
    { id: 'off', label: 'stopped or turned off' },
  ]
  const volume = $derived(`${Math.round(general.soundVolume * 100)}%`)

  const play = (sound: Sound) => api.playSound(sound, $state.snapshot(general))

  async function choose(sound: Sound) {
    const file = await open({ filters: [{ name: 'sounds', extensions: ['wav', 'mp3', 'ogg', 'opus', 'flac', 'm4a', 'aac', 'wma'] }] })
    if (!file || !(await attempt(api.importSound(sound, file)))) return
    general.customSounds[sound] = file.split(/[\\/]/).pop()!
    saveSettings()
    play(sound)
  }

  function restore(sound: Sound) {
    general.customSounds[sound] = ''
    saveSettings()
    play(sound)
  }
</script>

{#snippet sound(id: Sound, label: string, custom: string)}
  <Row {label} hint={custom || 'default sound'} off={!general.sounds}>
    <div class="buttons">
      {#if custom}
        <button class="icon-button" disabled={!general.sounds} {@attach tooltip('use the default sound')} onclick={() => restore(id)}><Icon name="undo" /></button>
      {/if}
      <button class="icon-button" disabled={!general.sounds} {@attach tooltip('play')} onclick={() => play(id)}><Icon name="play" size={14} /></button>
    </div>
    <button class="button" disabled={!general.sounds} aria-label="choose a sound for {label}" onclick={() => choose(id)}>choose</button>
  </Row>
{/snippet}

<h2>notifications</h2>
<div class="panel">
  <Row label="show notifications" hint="a small note in the corner, never visible in recordings"><Toggle label="show notifications" bind:checked={general.notifications} onchange={saveSettings} /></Row>
  <Row label="play sounds" hint="your own can be up to 10 seconds, longer ones are cut"><Toggle label="play sounds" bind:checked={general.sounds} onchange={saveSettings} /></Row>
  <Row label="volume" off={!general.sounds}>
    <div class="slider">
      <Slider
        label="volume"
        bind:value={general.soundVolume}
        reset={0.5}
        text={volume}
        disabled={!general.sounds}
        onchange={() => {
          saveSettings()
          play('saved')
        }}
      />
    </div>
    <span class="mono value">{volume}</span>
  </Row>
  {#each sounds as { id, label } (id)}
    {@render sound(id, label, general.customSounds[id])}
  {/each}
</div>

<style>
  .slider {
    display: flex;
    width: 200px;
  }

  .value {
    width: 42px;
    text-align: right;
    color: var(--dim);
  }

  .buttons {
    display: flex;
  }
</style>
