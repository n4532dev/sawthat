<script lang="ts">
  import type { Info, Platform } from '../api'
  import Select from '../ui/Select.svelte'
  import Toggle from '../ui/Toggle.svelte'
  import CategoryPicker from './CategoryPicker.svelte'
  import Row from './Row.svelte'

  let { info, platforms, onchange }: { info: Info; platforms: Platform[]; onchange: () => void } = $props()

  const twitch = $derived(platforms.includes('twitch'))
  const youtube = $derived(platforms.includes('youtube'))
  const both = $derived(twitch && youtube)

  function setTags(text: string) {
    info.tags = text
      .split(/[,\s]+/)
      .filter(Boolean)
      .slice(0, 10)
    onchange()
  }
</script>

<Row label="title" hint={info.title ? undefined : youtube && !twitch ? 'empty uses the name of the game' : 'empty leaves it as it is'}>
  <input class="field" aria-label="title" maxlength={youtube && !twitch ? 100 : 140} spellcheck="false" bind:value={info.title} {onchange} />
</Row>
{#if twitch}
  <Row label="game" hint={both ? 'on twitch. youtube does not let apps set it' : undefined}><CategoryPicker {info} {onchange} /></Row>
  <Row label="tags" hint={both ? 'on twitch, with commas in between' : 'with commas in between'}>
    <input class="field" aria-label="tags" spellcheck="false" value={info.tags.join(', ')} onchange={(e) => setTags(e.currentTarget.value)} />
  </Row>
{/if}
{#if youtube}
  <Row label="who can watch" hint={both ? 'on youtube' : undefined}>
    <Select
      label="who can watch"
      width="var(--field, 260px)"
      bind:value={info.privacy}
      {onchange}
      options={[
        { value: 'public', label: 'everyone' },
        { value: 'unlisted', label: 'people with the link' },
        { value: 'private', label: 'only me' },
      ]}
    />
  </Row>
  <Row label="made for kids" hint="youtube turns the chat off for these"><Toggle label="made for kids" bind:checked={info.forKids} {onchange} /></Row>
{/if}

<style>
  input {
    width: var(--field, 260px);
    text-transform: none;
  }
</style>
