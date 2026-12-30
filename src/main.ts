import '@fontsource-variable/geist'
import '@fontsource-variable/geist-mono'
import { mount } from 'svelte'
import './app.css'
import App from './App.svelte'
import Chat from './lib/Chat.svelte'
import TrayMenu from './lib/TrayMenu.svelte'

document.addEventListener('contextmenu', (e) => e.preventDefault())

const view = location.hash.slice(1)
if (view) document.documentElement.classList.add(view)

export default mount({ tray: TrayMenu, chat: Chat }[view] ?? App, { target: document.getElementById('app')! })
