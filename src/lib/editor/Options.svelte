<script lang="ts">
  import { tick } from 'svelte'
  import { api, type Font, type Overlay, type OverlayKind, type TransitionKind } from '../api'
  import Color from '../ui/Color.svelte'
  import Icon from '../ui/Icon.svelte'
  import Select from '../ui/Select.svelte'
  import Slider from '../ui/Slider.svelte'
  import Toggle from '../ui/Toggle.svelte'
  import { tooltip } from '../ui/tooltip'
  import type { Edits } from './edits.svelte'
  import { fontOptions, kinds, ownFonts, restyle, textStyles } from './overlays'
  import { edgeTransitions, transitions } from './transitions'

  interface Props {
    edits: Edits
    aspect: number
    onadd: (kind: OverlayKind) => void
    ontransition: () => void
    onpreview: (index: number) => void
  }
  let { edits, aspect, onadd, ontransition, onpreview }: Props = $props()

  let input = $state<HTMLTextAreaElement>()
  let installed = $state.raw<Font[]>([])
  api.fonts().then((found) => (installed = found))
  const fonts = $derived(fontOptions(installed))
  const overlay = $derived(edits.overlay)
  const transition = $derived(edits.transition)
  const index = $derived(edits.selected?.index ?? 0)
  const choices = $derived(edits.isEdge(index) ? edgeTransitions(index === 0) : transitions)

  export async function editText() {
    await tick()
    input?.focus()
    input?.select()
  }

  const change = (values: Partial<Overlay>) => restyle(edits.overlays[index], values, aspect)

  function setFont(name: string) {
    const font = [...ownFonts, ...installed].find((f) => f.name === name)
    if (font) change({ font })
  }

  function mark(e: Event) {
    if (e.target !== input) edits.mark()
  }

  function typing(e: KeyboardEvent) {
    if (e.key === 'Escape' || (e.key === 'Enter' && !e.shiftKey)) {
      e.preventDefault()
      e.stopPropagation()
      input?.blur()
    }
  }

  function useEverywhere() {
    const { kind, duration } = transition!
    for (let i = 1; i < edits.segments.length; i++) edits.transitions[i] = { kind, duration }
  }
</script>

<div class="options" role="toolbar" tabindex="-1" aria-label="elements and transitions" onpointerdowncapture={mark} onkeydowncapture={mark}>
  {#if overlay}
    {#if overlay.kind === 'text'}
      <textarea class="field" rows="1" aria-label="text" spellcheck="false" bind:this={input} value={overlay.text} onfocus={() => edits.mark()} oninput={(e) => change({ text: e.currentTarget.value })} onkeydown={typing}></textarea>
      <Select plain label="font" value={overlay.font.name} options={fonts} onchange={setFont} />
      <Select plain label="text style" value={overlay.style} options={textStyles} onchange={(style) => change({ style })} />
    {/if}
    {#if overlay.kind !== 'image' && overlay.kind !== 'blur'}<Color label="color" value={overlay.color} onpick={(color) => (overlay.color = color)} />{/if}
    {#if overlay.kind === 'box' || overlay.kind === 'circle'}
      <label>fill <Toggle label="fill" bind:checked={overlay.filled} /></label>
      <label class="slider">line <Slider label="line thickness" min={0.002} max={0.04} step={0.001} reset={0.008} disabled={overlay.filled} bind:value={overlay.thickness} /></label>
    {/if}
    {#if overlay.kind === 'blur'}
      <label class="slider">strength <Slider label="blur strength" min={0.1} reset={0.5} bind:value={overlay.strength} /></label>
    {:else}
      <label class="slider">opacity <Slider label="opacity" min={0.05} reset={1} bind:value={overlay.opacity} /></label>
      <label class="slider">fade <Slider label="fade in and out" max={1} step={0.05} reset={0.2} text="{overlay.fade}s" bind:value={overlay.fade} /></label>
    {/if}
    <button class="icon-button" {@attach tooltip('bring to front')} disabled={index === edits.overlays.length - 1} onclick={() => edits.raiseOverlay(index)}><Icon name="front" /></button>
    <button class="icon-button" {@attach tooltip('duplicate')} onclick={() => edits.addOverlay({ ...$state.snapshot(overlay), x: Math.min(1, overlay.x + 0.03), y: Math.min(1, overlay.y + 0.03) })}><Icon name="copy" /></button>
    <button class="icon-button" {@attach tooltip('delete|del')} onclick={() => edits.removeOverlay(index)}><Icon name="trash" /></button>
    <button class="link" onclick={() => (edits.selected = null)}>done</button>
  {:else if transition}
    <Select plain label="transition" value={transition.kind} options={choices} onchange={(kind: TransitionKind) => (transition.kind = kind)} />
    <label class="slider wide">length <Slider label="transition length" min={0.1} max={2} step={0.05} reset={0.5} text="{transition.duration}s" bind:value={transition.duration} /></label>
    <b class="mono">{edits.overlap(index).toFixed(2)}s</b>
    <button class="link" onclick={() => onpreview(index)}>preview</button>
    {#if !edits.isEdge(index) && edits.segments.length > 2}<button class="link" onclick={useEverywhere}>use for all</button>{/if}
    <button class="link" onclick={() => edits.setTransition(index, null)}>remove</button>
    <button class="link" onclick={() => (edits.selected = null)}>done</button>
  {:else}
    {#each kinds as { kind, icon }}
      <button class="link add" {@attach tooltip(kind === 'text' ? 'add text|t' : `add ${kind}`)} onclick={() => onadd(kind)}><Icon name={icon} size={14} />{kind}</button>
    {/each}
    <hr />
    <button class="link add" {@attach tooltip('add transition at the nearest cut')} onclick={ontransition}><Icon name="transition" size={14} />transition</button>
  {/if}
</div>

<style>
  .options {
    display: flex;
    justify-content: center;
    align-items: center;
    gap: 4px;
    height: 38px;
    padding: 0 24px;
    flex: none;
    outline: 0;
  }

  textarea {
    width: 220px;
    min-width: 90px;
    margin-right: 6px;
    padding: 5px 10px;
    font: inherit;
    color: inherit;
    line-height: 20px;
    border: 0;
    border-radius: var(--round);
    outline: 0;
    resize: none;
    scrollbar-width: none;
  }

  label {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0 6px;
    font: 12px var(--mono);
    color: var(--dim);
  }

  .slider {
    width: 116px;
  }

  .wide {
    width: 190px;
  }

  b {
    width: 42px;
    margin-right: 8px;
    font-weight: 400;
    color: var(--mid);
  }

  .link {
    height: 28px;
    padding: 0 10px;
  }

  .link:hover {
    background: var(--raised);
  }

  .add {
    display: inline-flex;
    align-items: center;
    gap: 7px;
  }

  hr {
    height: 14px;
    margin: 0 6px;
    border: 0;
    border-left: 1px solid var(--line-strong);
  }
</style>
