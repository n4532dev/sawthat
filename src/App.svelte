<script lang="ts">
  import { fade } from 'svelte/transition'
  import Editor from './lib/editor/Editor.svelte'
  import Library from './lib/library/Library.svelte'
  import Settings from './lib/settings/Settings.svelte'
  import { app, dismiss, start } from './lib/state.svelte'
  import StillLiveDialog from './lib/StillLiveDialog.svelte'
  import Titlebar from './lib/Titlebar.svelte'
  import UpdateDialog from './lib/UpdateDialog.svelte'
  import Icon, { logo } from './lib/ui/Icon.svelte'

  const item = $derived(app.items.find((i) => i.id === app.open))

  start()
</script>

<div class="app">
  <Titlebar />
  {#if app.ready}
    {#if app.tab === 'settings'}
      <Settings />
    {:else}
      <div class="page" hidden={!!item}><Library /></div>
      {#if item}
        {#key item.id}<Editor {item} />{/key}
      {/if}
    {/if}
  {/if}
</div>

{#if app.askUpdate}<UpdateDialog />{/if}
{#if app.askClose && app.status?.streaming}<StillLiveDialog />{/if}

<div class="notices" aria-live="polite">
  {#each app.notices as notice (notice.id)}
    <div out:fade={{ duration: 150 }}>
      <svg viewBox="0 0 1024 1024" aria-hidden="true"><path d={logo} /></svg>
      <span>{notice.text}</span>
      {#if notice.action}
        <button
          class="link"
          onclick={() => {
            notice.action?.run()
            dismiss(notice.id)
          }}>{notice.action.label}</button
        >
      {/if}
      <button class="icon-button" aria-label="dismiss" onclick={() => dismiss(notice.id)}><Icon name="close" size={14} /></button>
    </div>
  {/each}
</div>

<style>
  .app {
    display: flex;
    flex-direction: column;
    height: 100%;
  }

  .page {
    flex: 1;
    min-height: 0;
    animation: fade 0.5s var(--ease);
  }

  .notices {
    position: fixed;
    right: 20px;
    bottom: 20px;
    z-index: 80;
    display: grid;
    gap: 8px;
    justify-items: end;
  }

  .notices div {
    display: flex;
    align-items: center;
    gap: 14px;
    min-height: 42px;
    padding: 6px 6px 6px 16px;
    max-width: 440px;
    background: var(--surface);
    border: 1px solid var(--line-strong);
    border-radius: var(--round-large);
    box-shadow: var(--shadow);
    animation: rise 0.4s var(--ease);
  }

  .notices span {
    user-select: text;
    overflow-wrap: anywhere;
  }

  .notices svg {
    width: 16px;
    height: 16px;
    flex: none;
    fill: var(--accent);
  }

  .notices .link {
    margin-left: 4px;
    color: var(--accent);
    white-space: nowrap;
  }

  .notices .link:hover {
    color: var(--text);
  }

  .notices .icon-button :global(svg) {
    width: 14px;
    height: 14px;
    fill: none;
  }

  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(14px);
    }
  }
</style>
