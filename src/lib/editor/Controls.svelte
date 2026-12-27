<script lang="ts">
  import { clock } from '../format'
  import Icon from '../ui/Icon.svelte'
  import Slider from '../ui/Slider.svelte'

  interface Props {
    time: number
    length: number
    playing: boolean
    volume: number
    hidden: boolean
    ontoggle: () => void
    onseek: (time: number) => void
    onmute: () => void
    onexit: () => void
  }
  let { time, length, playing, volume = $bindable(), hidden, ontoggle, onseek, onmute, onexit }: Props = $props()

  function drag(e: PointerEvent) {
    const bar = e.currentTarget as HTMLElement
    if (e.type === 'pointerdown') bar.setPointerCapture(e.pointerId)
    else if (!bar.hasPointerCapture(e.pointerId)) return
    const box = bar.getBoundingClientRect()
    onseek(Math.max(0, Math.min(1, (e.clientX - box.left) / box.width)) * length)
  }
</script>

<div class={['controls', { hidden }]}>
  <div class="seek" role="slider" tabindex="0" aria-label="position" aria-valuemin={0} aria-valuemax={length} aria-valuenow={time} aria-valuetext={clock(time)} onpointerdown={drag} onpointermove={drag}>
    <div><i style:width="{(time / length) * 100}%"></i></div>
  </div>
  <div class="row">
    <button class="icon-button" aria-label={playing ? 'pause' : 'play'} onclick={ontoggle}><Icon name={playing ? 'pause' : 'play'} size={20} /></button>
    <button class="icon-button" aria-label={volume ? 'mute' : 'unmute'} onclick={onmute}><Icon name={volume ? 'volume' : 'muted'} size={20} /></button>
    <div class="volume"><Slider label="playback volume" bind:value={volume} reset={1} /></div>
    <span class="mono">{clock(time)} / {clock(length)}</span>
    <button class="icon-button exit" aria-label="exit fullscreen" onclick={onexit}><Icon name="shrink" size={20} /></button>
  </div>
</div>

<style>
  .controls {
    position: absolute;
    inset: auto 0 0;
    z-index: 5;
    padding: 60px 28px 18px;
    background: linear-gradient(transparent, rgb(0 0 0 / 0.75));
    transition: opacity 0.3s var(--ease);
  }

  .hidden:not(:has(:focus-visible)) {
    opacity: 0;
    pointer-events: none;
  }

  .seek {
    padding: 9px 0;
    border-radius: var(--round);
    touch-action: none;
  }

  .seek div {
    height: 4px;
    background: rgb(255 255 255 / 0.25);
    border-radius: 3px;
    overflow: hidden;
    transition: height 0.2s var(--ease);
  }

  .seek:hover div {
    height: 6px;
  }

  .seek i {
    display: block;
    height: 100%;
    background: var(--accent);
  }

  .row {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .icon-button,
  .icon-button:hover:not(:disabled) {
    width: 38px;
    height: 38px;
    color: var(--text);
    background: none;
  }

  .icon-button:hover:not(:disabled) {
    background: rgb(255 255 255 / 0.12);
  }

  .volume {
    display: flex;
    width: 110px;
  }

  span {
    margin-left: 12px;
  }

  .exit {
    margin-left: auto;
  }
</style>
