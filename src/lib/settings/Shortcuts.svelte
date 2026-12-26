<script lang="ts">
  import { api, type ShortcutPlace, type Shortcuts } from '../api'
  import { attempt } from '../state.svelte'
  import Toggle from '../ui/Toggle.svelte'
  import Row from './Row.svelte'

  let shortcuts = $state<Shortcuts>({ programs: false, desktop: false })

  const refresh = () => api.shortcuts().then((found) => (shortcuts = found))
  refresh()

  async function change(place: ShortcutPlace, on: boolean) {
    await attempt(api.setShortcut(place, on))
    refresh()
  }
</script>

<Row label="programs shortcut" hint="lists sawthat in the start menu">
  <Toggle label="programs shortcut" bind:checked={() => shortcuts.programs, (on) => change('programs', on)} />
</Row>
<Row label="desktop shortcut"><Toggle label="desktop shortcut" bind:checked={() => shortcuts.desktop, (on) => change('desktop', on)} /></Row>
