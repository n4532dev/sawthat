<script lang="ts">
  import { untrack } from 'svelte'
  import { api, type Edit, type Item } from '../api'
  import { clock } from '../format'
  import { attempt } from '../state.svelte'
  import Modal from '../ui/Modal.svelte'
  import Select from '../ui/Select.svelte'
  import Toggle from '../ui/Toggle.svelte'
  import type { Edits } from './edits.svelte'
  import { render } from './overlays'

  let { item, edits, onclose }: { item: Item; edits: Edits; onclose: () => void } = $props()

  let title = $state(untrack(() => item.title))
  let height = $state(0)
  let maxSize = $state(0)
  let separate = $state(false)

  const even = (v: number) => Math.round(v / 2) * 2
  const width = $derived(even(item.width * (edits.crop?.w ?? 1)))
  const full = $derived(even(item.height * (edits.crop?.h ?? 1)))
  const sizes = $derived([
    { value: 0, label: `${width} x ${full}`, hint: 'same size' },
    ...[1440, 1080, 720, 480].filter((h) => h < full).map((h) => ({ value: h, label: `${even((width * h) / full)} x ${h}` })),
  ])
  const limits = [0, 10, 25, 50, 100, 500].map((mb) => ({ value: mb, label: mb ? `under ${mb} mb` : 'no limit' }))

  async function send(edit: Edit) {
    const overlays = await Promise.all(edit.overlays.map((o) => render(o, item.width, item.height)))
    await api.exportVideo({ id: item.id, title, height, maxSize, separate, ...edit, overlays: overlays.filter((o) => o !== null) })
  }

  async function run() {
    onclose()
    await attempt(send(edits.snapshot()))
  }
</script>

<Modal title="export" {onclose}>
  <form
    onsubmit={(e) => {
      e.preventDefault()
      run()
    }}
  >
    <label class="row">name <input class="field" data-autofocus bind:value={title} spellcheck="false" /></label>
    <div class="row">size <Select label="size" width="200px" bind:value={height} options={sizes} /></div>
    <div class="row">file limit <Select label="file limit" width="200px" bind:value={maxSize} options={limits} /></div>
    {#if item.tracks.length > 1}
      <div class="row">keep separate audio tracks <Toggle label="keep separate audio tracks" bind:checked={separate} /></div>
    {/if}
    <footer>
      <span class="mono">{clock(edits.length)}</span>
      <button type="button" class="button" onclick={onclose}>cancel</button>
      <button class="button solid">export</button>
    </footer>
  </form>
</Modal>

<style>
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 42px;
    color: var(--mid);
  }

  .row :global(.select) {
    color: var(--text);
  }

  input {
    width: 200px;
    color: var(--text);
  }

  footer {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 20px;
  }

  footer span {
    margin-right: auto;
    color: var(--dim);
  }
</style>
