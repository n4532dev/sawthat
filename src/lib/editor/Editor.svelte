<script lang="ts" module>
  const ratios = [
    { label: 'free', value: null },
    { label: '16:9', value: 16 / 9 },
    { label: '9:16', value: 9 / 16 },
    { label: '1:1', value: 1 },
    { label: '4:5', value: 4 / 5 },
  ]
  let master = 1
</script>

<script lang="ts">
  import { open as openFile } from '@tauri-apps/plugin-dialog'
  import { untrack } from 'svelte'
  import { api, type Crop, type EditorTrack, type Item, type OverlayKind } from '../api'
  import { bytes, dayName, precise, timeOfDay } from '../format'
  import { app, attempt, notify } from '../state.svelte'
  import Icon from '../ui/Icon.svelte'
  import Modal from '../ui/Modal.svelte'
  import Slider from '../ui/Slider.svelte'
  import { tooltip } from '../ui/tooltip'
  import Controls from './Controls.svelte'
  import CropBox from './CropBox.svelte'
  import Drawing from './Drawing.svelte'
  import { Edits } from './edits.svelte'
  import ExportDialog from './ExportDialog.svelte'
  import Handles from './Handles.svelte'
  import Options from './Options.svelte'
  import { create, isShown } from './overlays'
  import { Player } from './player.svelte'
  import Timeline from './Timeline.svelte'
  import { layerStyle } from './transitions'

  let { item }: { item: Item } = $props()

  const id = untrack(() => item.id)
  const edits = untrack(() => new Edits(item))
  let span = $state(untrack(() => item.duration))
  let stage: HTMLElement
  let videos: HTMLVideoElement[] = $state([])
  let options = $state<Options>()
  let player = $state<Player>()
  let tracks = $state<EditorTrack[]>([])
  let loading = $state(true)
  let cropping = $state(false)
  let ratio = $state<number | null>(null)
  let exporting = $state(false)
  let deleting = $state(false)
  let volume = $state(master)
  let stageWidth = $state(0)
  let stageHeight = $state(0)
  let fullscreenElement = $state<Element | null>()
  let idle = $state(false)
  let lastVolume = 1

  const long = $derived(item.duration >= 3600)
  const time = $derived(player?.time ?? 0)
  const whole: Crop = { x: 0, y: 0, w: 1, h: 1 }
  const view = $derived(cropping ? whole : (edits.crop ?? whole))
  const frame = $derived(`width:${100 / view.w}%;height:${100 / view.h}%;left:${(-view.x / view.w) * 100}%;top:${(-view.y / view.h) * 100}%`)
  const zoomSpan = $derived(Math.log(item.duration / Math.min(1, item.duration)) || 1)

  const full = $derived(!!fullscreenElement)
  const aspect = $derived(item.width / item.height)
  const blend = $derived(cropping ? null : edits.blend(time))

  const layers = $derived(
    [0, 1].map((deck) => {
      const front = deck === (player?.front ?? 0)
      const at = front ? time : blend?.other
      if (at == null) return { time: 0, style: 'visibility:hidden', overlays: [] }
      const style = blend ? layerStyle(blend.kind, blend.progress, front === blend.incoming, edits.isEdge(blend.index)) : ''
      return { time: at, style, overlays: edits.overlays.filter((o) => isShown(o, at)) }
    }),
  )

  const box = $derived.by(() => {
    const aspect = (item.width * view.w) / (item.height * view.h)
    const width = Math.min(stageWidth, stageHeight * aspect)
    return { width, height: width / aspect }
  })

  $effect(() => {
    const p = untrack(() => new Player(videos, item, edits))
    player = p
    p.setMaster(untrack(() => volume))
    api
      .openEditor(id)
      .then((found) => {
        tracks = found
        p.connect(found)
      })
      .catch((e) => notify(String(e)))
      .finally(() => (loading = false))
    return () => {
      p.close()
      api.closeEditor()
    }
  })

  $effect(() => player?.setVolumes([...edits.volumes]))
  $effect(() => {
    master = volume
    player?.setMaster(volume)
  })

  let saving = 0
  let first = true
  $effect(() => {
    const edit = edits.changed ? edits.snapshot() : (false as const)
    if (first) {
      first = false
      return
    }
    clearTimeout(saving)
    saving = window.setTimeout(() => {
      api.updateItem(id, { edit })
      const stored = app.items.find((i) => i.id === id)
      if (stored) stored.edit = edit || undefined
    }, 500)
  })

  function toggle() {
    if (!player) return
    if (player.playing) return player.pause()
    if (edits.next(player.time) === null) player.seek(edits.segments[0][0])
    player.play()
  }

  function seek(t: number) {
    player?.seek(Math.max(0, Math.min(item.duration - 0.5 / item.fps, t)))
  }

  function step(frames: number) {
    player?.pause()
    seek((Math.floor(time * item.fps + 0.01) + frames + 0.5) / item.fps)
  }

  function skip(seconds: number) {
    seek(full ? edits.toSource(edits.toOutput(time) + seconds) : time + seconds)
  }

  function cut() {
    const { kind, index } = edits.selected ?? { kind: 'segment', index: edits.at(time) }
    if (kind === 'overlay') edits.removeOverlay(index)
    else if (kind === 'transition') edits.setTransition(index, null)
    else if (index >= 0) edits.remove(index)
  }

  async function add(kind: OverlayKind) {
    const start = edits.next(time) ?? edits.segments[0][0]
    let path = ''
    if (kind === 'image') {
      const chosen = await openFile({ filters: [{ name: 'pictures', extensions: ['png', 'jpg', 'jpeg', 'webp', 'gif', 'bmp'] }] })
      if (!chosen) return
      path = await api.importImage(id, chosen)
    }
    player?.pause()
    cropping = false
    edits.addOverlay(await create(kind, start, Math.min(item.duration, start + 3), edits.crop ?? whole, aspect, path))
    if (start !== time) seek(start)
    if (kind === 'text') options?.editText()
  }

  function addTransition() {
    const ends = [edits.segments[0][0], ...edits.segments.map(([, b]) => b)]
    const distance = ends.map((t, i) => Math.min(Math.abs(t - time), Math.abs((edits.segments[i]?.[0] ?? t) - time)))
    pickTransition(distance.indexOf(Math.min(...distance)))
  }

  function pickTransition(index: number) {
    if (edits.transitions[index]) edits.select('transition', index)
    else edits.setTransition(index, { kind: edits.isEdge(index) ? 'fadeblack' : 'fade', duration: 0.5 })
  }

  function previewTransition(index: number) {
    const before = edits.segments[index - 1]
    seek(before ? Math.max(before[0], before[1] - edits.overlap(index) - 0.7) : edits.segments[0][0])
    if (!player?.playing) player?.play()
  }

  function clickPicture() {
    if (!full && edits.overlay) edits.selected = null
    else toggle()
  }

  function toggleFullscreen() {
    if (full) return document.exitFullscreen()
    if (cropping) toggleCrop()
    edits.selected = null
    return stage.requestFullscreen()
  }

  function toggleMute() {
    if (volume) lastVolume = volume
    volume = volume ? 0 : lastVolume
  }

  let idleTimer = 0
  function wake() {
    idle = false
    clearTimeout(idleTimer)
    idleTimer = window.setTimeout(() => (idle = true), 2200)
  }

  const inPicture = (value: number | null) => (value === null ? null : (value * item.height) / item.width)

  function setRatio(value: number | null) {
    edits.mark()
    ratio = inPicture(value)
    if (!ratio) return
    const w = Math.min(1, ratio)
    const h = w / ratio
    edits.crop = { x: (1 - w) / 2, y: (1 - h) / 2, w, h }
  }

  function toggleCrop() {
    cropping = !cropping
    edits.selected = null
    if (cropping && !edits.crop) edits.crop = { ...whole }
    if (!cropping && edits.crop && edits.crop.w > 0.999 && edits.crop.h > 0.999) edits.crop = null
  }

  function clearCrop() {
    edits.mark()
    edits.crop = null
    ratio = null
    cropping = false
  }

  function rename(e: Event) {
    const title = (e.currentTarget as HTMLInputElement).value.trim()
    if (title && title !== item.title) attempt(api.updateItem(item.id, { title }))
  }

  async function remove() {
    deleting = false
    app.open = null
    await attempt(api.deleteItems([item.id]))
  }

  function leave() {
    if (cropping) toggleCrop()
    else if (edits.overlay || edits.transition) edits.selected = null
    else app.open = null
  }

  function key(e: KeyboardEvent) {
    const focused = document.activeElement
    if (exporting || deleting || focused instanceof HTMLInputElement || focused instanceof HTMLTextAreaElement) return
    if (full) wake()
    const ctrl = e.ctrlKey
    const watching = {
      ArrowUp: () => (volume = Math.min(1, volume + 0.05)),
      ArrowDown: () => (volume = Math.max(0, volume - 0.05)),
      KeyM: toggleMute,
      Escape: toggleFullscreen,
    }
    const editing = {
      KeyS: () => edits.split(time),
      KeyI: () => edits.trimHere(0, time),
      KeyO: () => edits.trimHere(1, time),
      KeyT: () => attempt(add('text')),
      KeyC: () => (ctrl ? attempt(api.copy([item.id])) : toggleCrop()),
      KeyE: () => (exporting = true),
      KeyZ: () => ctrl && (e.shiftKey ? edits.redo() : edits.undo()),
      KeyY: () => ctrl && edits.redo(),
      Delete: cut,
      Backspace: cut,
      Escape: leave,
    }
    const actions: Record<string, () => void> = {
      Space: toggle,
      ArrowLeft: () => (e.shiftKey ? step(-1) : skip(-5)),
      ArrowRight: () => (e.shiftKey ? step(1) : skip(5)),
      Comma: () => step(-1),
      Period: () => step(1),
      Home: () => seek(edits.segments[0][0]),
      End: () => seek(edits.segments.at(-1)![1]),
      KeyF: toggleFullscreen,
      ...(full ? watching : editing),
    }
    if (!actions[e.code]) return
    e.preventDefault()
    actions[e.code]()
  }
</script>

<svelte:window onkeydown={key} />
<svelte:document bind:fullscreenElement />

<div class="editor">
  <div class="head">
    <button class="icon-button" {@attach tooltip('back|esc')} onclick={() => (app.open = null)}><Icon name="back" /></button>
    <input class="name field" value={item.title} aria-label="title" spellcheck="false" onchange={rename} onkeydown={(e) => e.key === 'Enter' && e.currentTarget.blur()} />
    <div class="meta mono">
      <span>{item.game}</span>
      <span>{dayName(item.created)} {timeOfDay(item.created)}</span>
      <span>{item.width}x{item.height}</span>
      <span>{item.fps} fps</span>
      <span>{bytes(item.size)}</span>
    </div>
    <button class="icon-button" {@attach tooltip(item.favorite ? 'remove favorite' : 'favorite')} onclick={() => attempt(api.updateItem(item.id, { favorite: !item.favorite }))}><Icon name="star" filled={item.favorite} /></button>
    <button class="icon-button" {@attach tooltip('copy file|ctrl c')} onclick={async () => (await attempt(api.copy([item.id]))) && notify('file copied')}><Icon name="copy" /></button>
    <button class="icon-button" {@attach tooltip('show in folder')} onclick={() => attempt(api.reveal(item.id))}><Icon name="folder" /></button>
    <button class="icon-button" {@attach tooltip('delete')} onclick={() => (deleting = true)}><Icon name="trash" /></button>
    <button class="button solid" onclick={() => (exporting = true)}>export</button>
  </div>

  <div class={['stage', { full, idle: idle && player?.playing }]} role="presentation" bind:this={stage} onpointermove={wake}>
    <div class="fit" bind:clientWidth={stageWidth} bind:clientHeight={stageHeight}>
      <div class={['picture', { cropping }]} style:width="{box.width}px" style:height="{box.height}px">
        <div class={['screen', { white: blend?.kind === 'fadewhite' }]}>
          {#each layers as layer, deck}
            <div class="layer" style={layer.style}>
              <div class="frame" style={frame}>
                <video bind:this={videos[deck]} preload="auto" disablepictureinpicture onclick={clickPicture} ondblclick={toggleFullscreen}></video>
                {#each layer.overlays as overlay (overlay)}
                  <Drawing {overlay} time={layer.time} steady={overlay === edits.overlay && !player?.playing} width={box.width / view.w} height={box.height / view.h} />
                {/each}
              </div>
            </div>
          {/each}
        </div>
        {#if cropping && edits.crop}
          <CropBox bind:crop={edits.crop} {ratio} onstart={() => edits.mark()} />
        {:else if !full && !player?.playing}
          <div class="frame over" style={frame}><Handles {edits} {time} {view} onedit={() => options?.editText()} /></div>
        {/if}
      </div>
      {#if player?.failed}<p class="failed">this video could not be played. it may be damaged, or use a codec windows cannot decode.</p>{/if}
    </div>
    {#if full}
      <Controls
        time={edits.toOutput(time)}
        length={edits.length}
        playing={!!player?.playing}
        hidden={idle && !!player?.playing}
        bind:volume
        ontoggle={toggle}
        onseek={(t) => seek(edits.toSource(t))}
        onmute={toggleMute}
        onexit={toggleFullscreen}
      />
    {/if}
  </div>

  {#if cropping}
    <div class="cropbar">
      {#each ratios as r}
        <button class={['link', { on: ratio === inPicture(r.value) }]} onclick={() => setRatio(r.value)}>{r.label}</button>
      {/each}
      <span class="mono">{Math.round((edits.crop?.w ?? 1) * item.width)}x{Math.round((edits.crop?.h ?? 1) * item.height)}</span>
      <button class="link" onclick={clearCrop}>remove crop</button>
      <button class="link on" onclick={toggleCrop}>done</button>
    </div>
  {:else}
    <Options bind:this={options} {edits} {aspect} onadd={(kind) => attempt(add(kind))} ontransition={addTransition} onpreview={previewTransition} />
  {/if}

  <div class="transport">
    <div class="side mono">
      <span class="time">{precise(time, long)}</span>
      <span>{precise(edits.length, long)}</span>
      {#if loading}<span class="shimmer">reading audio</span>{/if}
    </div>
    <div class="play">
      <button class="icon-button" {@attach tooltip('previous frame|,')} onclick={() => step(-1)}><Icon name="stepBack" /></button>
      <button class="icon-button" {@attach tooltip('back 5 seconds|left')} onclick={() => skip(-5)}><Icon name="jumpBack" /></button>
      <button class="icon-button main" {@attach tooltip(player?.playing ? 'pause|space' : 'play|space')} onclick={toggle}><Icon name={player?.playing ? 'pause' : 'play'} /></button>
      <button class="icon-button" {@attach tooltip('forward 5 seconds|right')} onclick={() => skip(5)}><Icon name="jumpForward" /></button>
      <button class="icon-button" {@attach tooltip('next frame|.')} onclick={() => step(1)}><Icon name="stepForward" /></button>
    </div>
    <div class="side tools">
      <button class="icon-button" {@attach tooltip('split|s')} disabled={!edits.canSplit(time)} onclick={() => edits.split(time)}><Icon name="split" /></button>
      <button class="icon-button" {@attach tooltip('delete selected|del')} disabled={edits.segments.length < 2 && !edits.overlay && !edits.transition} onclick={cut}><Icon name="trash" /></button>
      <button class={['icon-button', { on: cropping }]} {@attach tooltip('crop|c')} onclick={toggleCrop}><Icon name="crop" /></button>
      <button class="icon-button" {@attach tooltip('undo|ctrl z')} disabled={!edits.canUndo} onclick={() => edits.undo()}><Icon name="undo" /></button>
      <button class="icon-button" {@attach tooltip('redo|ctrl y')} disabled={!edits.canRedo} onclick={() => edits.redo()}><Icon name="redo" /></button>
      <button class="icon-button" {@attach tooltip('fullscreen|f')} onclick={toggleFullscreen}><Icon name="fullscreen" /></button>
      <label>zoom <Slider label="timeline zoom" bind:value={() => Math.log(item.duration / span) / zoomSpan, (v) => (span = item.duration / Math.exp(v * zoomSpan))} /></label>
      <label>volume <Slider label="playback volume" bind:value={volume} reset={1} /></label>
    </div>
  </div>

  <Timeline {item} {tracks} {edits} {time} bind:span onseek={seek} ontransition={pickTransition} />
</div>

{#if exporting}<ExportDialog {item} {edits} onclose={() => (exporting = false)} />{/if}

{#if deleting}
  <Modal title="delete this video?" onclose={() => (deleting = false)}>
    <p class="hint">the file moves to the recycle bin</p>
    <div class="actions">
      <button class="button" onclick={() => (deleting = false)}>cancel</button>
      <button class="button solid" data-autofocus onclick={remove}>delete</button>
    </div>
  </Modal>
{/if}

<style>
  .editor {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
    animation: fade 0.5s var(--ease);
  }

  .head {
    display: flex;
    align-items: center;
    gap: 2px;
    height: 46px;
    padding: 0 24px 0 14px;
    flex: none;
  }

  .name {
    flex: 1;
    min-width: 80px;
    margin: 0 16px 0 4px;
    font-size: 16px;
    font-weight: 600;
    letter-spacing: -0.01em;
    text-overflow: ellipsis;
  }

  .name:not(:hover, :focus) {
    background: none;
  }

  .meta {
    display: flex;
    gap: 16px;
    margin-right: 12px;
    color: var(--dim);
    white-space: nowrap;
  }

  .head .button {
    margin-left: 10px;
  }

  .stage {
    flex: 1;
    min-height: 0;
    padding: 10px 24px 14px;
  }

  .fit {
    display: grid;
    place-items: center;
    width: 100%;
    height: 100%;
    position: relative;
  }

  .full {
    padding: 0;
    background: #000;
  }

  .full.idle {
    cursor: none;
  }

  .picture {
    position: relative;
  }

  .screen {
    position: absolute;
    inset: 0;
    overflow: hidden;
    background: #000;
    border-radius: var(--round-large);
  }

  .screen.white {
    background: #fff;
  }

  .full .screen,
  .cropping .screen {
    border-radius: 0;
  }

  .cropping {
    clip-path: inset(-10px);
  }

  .layer {
    position: absolute;
    inset: 0;
    overflow: hidden;
  }

  .frame {
    position: absolute;
  }

  .over {
    pointer-events: none;
  }

  video {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: fill;
  }

  .failed {
    position: absolute;
    max-width: 340px;
    text-align: center;
    color: var(--mid);
  }

  .cropbar {
    flex: none;
    display: flex;
    justify-content: center;
    align-items: center;
    gap: 4px;
    height: 38px;
  }

  .cropbar span {
    min-width: 84px;
    margin: 0 12px;
    text-align: center;
    color: var(--dim);
  }

  .cropbar .link {
    height: 28px;
    padding: 0 10px;
  }

  .cropbar .on {
    color: var(--text);
    background: var(--raised);
  }

  .transport {
    display: flex;
    align-items: center;
    height: 50px;
    padding: 0 24px;
    flex: none;
  }

  .side {
    display: flex;
    align-items: center;
    flex: 1 1 0;
    gap: 14px;
    color: var(--dim);
  }

  .time {
    color: var(--text);
  }

  .play {
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .main,
  .main:hover:not(:disabled) {
    margin: 0 4px;
    width: 34px;
    height: 34px;
    color: var(--surface);
    background: var(--text);
    border-radius: 50%;
  }

  .main:hover:not(:disabled) {
    background: #fff;
  }

  .tools {
    justify-content: flex-end;
    gap: 2px;
  }

  .tools label {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 122px;
    margin-left: 12px;
    font: 12px var(--mono);
  }

  .hint {
    color: var(--mid);
  }

  @media (max-width: 1100px) {
    .tools label {
      width: 108px;
      margin-left: 8px;
    }

    .meta span:nth-child(n + 3) {
      display: none;
    }
  }
</style>
