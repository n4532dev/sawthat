<script lang="ts">
  import { listen } from '@tauri-apps/api/event'
  import { getCurrentWindow } from '@tauri-apps/api/window'
  import { tick } from 'svelte'
  import { api, type ChatMessage, type ChatSource, type Role, type Settings } from './api'
  import Icon from './ui/Icon.svelte'
  import Select from './ui/Select.svelte'
  import { tooltip } from './ui/tooltip'

  const win = getCurrentWindow()
  const marks: Record<string, { letter: string; color: string }> = {
    twitch: { letter: 't', color: '#a970ff' },
    youtube: { letter: 'y', color: '#ff5c5c' },
    kick: { letter: 'k', color: '#53fc18' },
    rumble: { letter: 'r', color: '#85c742' },
  }
  const roles: Record<Role, string> = { owner: 'streamer', moderator: 'mod', vip: 'vip', subscriber: 'sub', verified: 'verified' }

  let look = $state<Settings['chat']>()
  let messages = $state<ChatMessage[]>([])
  let sources = $state<ChatSource[]>([])
  let list = $state<HTMLElement>()
  let following = $state(true)
  let text = $state('')
  let target = $state<string | null>(null)
  let sending = $state(false)
  let error = $state('')
  let hint = $state(false)

  const writable = $derived(sources.filter((s) => s.writable && s.phase === 'connected'))
  const targets = $derived([{ value: null as string | null, label: 'everywhere' }, ...writable.map((s) => ({ value: s.channel as string | null, label: s.name }))])

  $effect(() => {
    if (target && !writable.some((s) => s.channel === target)) target = null
  })

  $effect(() => {
    if (!look) return
    document.documentElement.classList.toggle('overlay', look.overlay)
    document.documentElement.style.setProperty('--shade', String(look.shade))
    if (!look.overlay) return
    hint = following = true
    const timer = setTimeout(() => (hint = false), 5000)
    return () => clearTimeout(timer)
  })

  async function toEnd() {
    await tick()
    if (following && list) list.scrollTop = list.scrollHeight
  }

  function add(more: ChatMessage[]) {
    messages.push(...more.filter((m) => !messages.some((known) => known.id === m.id && known.platform === m.platform)))
    if (following && messages.length > 200) messages.splice(0, messages.length - 200)
    toEnd()
  }

  function scrolled() {
    if (list) following = list.scrollHeight - list.scrollTop - list.clientHeight < 30
  }

  async function start() {
    await Promise.all([
      listen<ChatMessage[]>('chat', (e) => add(e.payload)),
      listen<string[]>('chat-removed', (e) => (messages = messages.filter((m) => !e.payload.includes(m.id)))),
      listen<ChatSource[]>('chat-sources', (e) => (sources = e.payload)),
      listen<Settings>('settings', (e) => (look = e.payload.chat)),
    ])
    const [settings, chat] = await Promise.all([api.settings(), api.chat()])
    look = settings.chat
    sources = chat.sources
    add(chat.messages)
  }
  start()

  async function send() {
    if (!text.trim() || sending) return
    sending = true
    error = ''
    try {
      await api.sendChat(text, target)
      text = ''
    } catch (e) {
      error = String(e)
    }
    sending = false
  }

  const describe = (s: ChatSource) => `${s.name}: ${s.phase === 'connected' ? 'connected' : s.note || 'connecting'}`
</script>

<svelte:window onresize={toEnd} />

{#if look}
  <main class={{ overlay: look.overlay }} style:font-size="{look.textSize}px">
    {#if !look.overlay}
      <header data-tauri-drag-region>
        {#each sources as source (source.channel)}
          <span class={['mark', { off: source.phase !== 'connected' }]} style:--mark={marks[source.platform]?.color} role="img" {@attach tooltip(describe(source))}>{marks[source.platform]?.letter}</span>
        {:else}
          <strong data-tauri-drag-region>chat</strong>
        {/each}
        <div data-tauri-drag-region></div>
        <button class="icon-button" {@attach tooltip(`lay it over the game${look.overlayKey ? `|${look.overlayKey}` : ''}`)} onclick={() => api.showChat(true)}><Icon name="pin" /></button>
        <button class="icon-button" aria-label="close" onclick={() => win.close()}><Icon name="close" /></button>
      </header>
    {/if}

    <div class="list" role="log" aria-label="chat" bind:this={list} onscroll={scrolled}>
      {#each messages as message (message.platform + message.id)}
        <p class={{ paid: message.paid }}>
          <span class="mark" style:--mark={marks[message.platform]?.color} aria-label={message.platform}>{marks[message.platform]?.letter}</span>
          {#each message.roles.slice(0, 2) as role}<small>{roles[role]}</small>{/each}
          <b style:color={message.color}>{message.name}</b>
          {#if message.paid}<small class="money">{message.paid}</small>{/if}
          {#each message.parts as part}{#if part.image}<img src={part.image} alt={part.text} title={part.text} onload={toEnd} />{:else}{part.text}{/if}{/each}
        </p>
      {:else}
        <div class="empty">
          {#if sources.length}
            {#each sources as source (source.channel)}<span>{describe(source)}</span>{/each}
          {:else}
            <span>no chat to show. sign in to twitch or youtube, or add your kick or rumble channel in the streaming settings.</span>
          {/if}
        </div>
      {/each}
    </div>

    {#if look.overlay}
      {#if hint}<div class="hint">clicks go through now. {look.overlayKey ? `press ${look.overlayKey} to get the window back` : 'open the chat from the tray icon to get the window back'}</div>{/if}
    {:else}
      {#if !following}
        <button
          class="button newest"
          onclick={() => {
            following = true
            toEnd()
          }}><Icon name="down" size={14} />newest</button
        >
      {/if}
      {#if error}<div class="error">{error}</div>{/if}
      <form
        onsubmit={(e) => {
          e.preventDefault()
          send()
        }}
      >
        <input class="field" aria-label="message" placeholder={writable.length ? 'say something' : 'nothing to write to'} disabled={!writable.length} maxlength="500" autocomplete="off" bind:value={text} />
        {#if writable.length > 1}<Select plain label="send to" bind:value={target} options={targets} />{/if}
        <button class="icon-button" {@attach tooltip('send|enter')} disabled={!text.trim() || sending || !writable.length}><Icon name="send" /></button>
      </form>
    {/if}
  </main>
{/if}

<style>
  main {
    position: relative;
    display: flex;
    flex-direction: column;
    height: 100%;
    line-height: 1.45;
  }

  header {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 44px;
    padding: 0 8px 0 14px;
    flex: none;
    font-size: 13.5px;
  }

  header div {
    flex: 1;
    align-self: stretch;
  }

  strong {
    font-weight: 600;
  }

  .mark {
    display: inline-grid;
    place-items: center;
    width: 1.25em;
    height: 1.25em;
    margin-right: 0.15em;
    font: 600 0.75em/1 var(--mono);
    color: #111;
    background: var(--mark);
    border-radius: 4px;
    vertical-align: 0.1em;
  }

  header .mark {
    width: 18px;
    height: 18px;
    margin: 0;
    font-size: 11px;
  }

  .off {
    background: none;
    color: var(--dim);
    box-shadow: inset 0 0 0 1px var(--line-strong);
  }

  .list {
    flex: 1;
    min-height: 0;
    padding: 4px 14px 8px;
    overflow-y: auto;
  }

  p {
    padding: 0.18em 0;
    overflow-wrap: anywhere;
    text-transform: none;
    user-select: text;
  }

  b {
    margin-right: 0.35em;
    font-weight: 600;
    color: var(--accent);
  }

  small {
    margin-right: 0.35em;
    font: 0.75em var(--mono);
    color: var(--dim);
  }

  .money {
    color: var(--accent);
  }

  .paid {
    margin: 2px -8px;
    padding: 0.3em 8px;
    background: var(--hover);
    border-radius: var(--round);
  }

  img {
    height: 1.7em;
    margin: -0.25em 0.1em;
    vertical-align: middle;
  }

  .empty {
    display: grid;
    gap: 4px;
    padding-top: 8px;
    font-size: 12.5px;
    color: var(--dim);
  }

  .newest {
    position: absolute;
    left: 50%;
    bottom: 58px;
    translate: -50%;
    box-shadow: var(--shadow);
  }

  form {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 6px 8px 10px 10px;
    font-size: 13.5px;
  }

  input {
    flex: 1;
    min-width: 0;
  }

  input:not(:placeholder-shown) {
    text-transform: none;
  }

  input:disabled:hover {
    background: var(--raised);
  }

  .error,
  .hint {
    padding: 4px 14px;
    font-size: 12.5px;
    color: var(--mid);
  }

  .overlay {
    text-shadow: 0 1px 2px rgb(0 0 0 / 0.9);
  }

  .overlay small {
    color: var(--text);
  }

  .overlay .mark {
    text-shadow: none;
  }

  .overlay .list {
    padding: 10px 14px;
    overflow: hidden;
  }

  .overlay .paid {
    background: rgb(36 36 36 / 0.7);
  }

  .overlay .hint {
    padding: 8px 14px 12px;
    color: var(--text);
  }
</style>
