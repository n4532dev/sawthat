import '@fontsource-variable/geist'
import '@fontsource-variable/geist-mono'
import { mount } from 'svelte'
import './app.css'
import App from './App.svelte'
import TrayMenu from './lib/TrayMenu.svelte'

document.addEventListener('contextmenu', (e) => e.preventDefault())

const tray = location.hash === '#tray'
document.documentElement.classList.toggle('tray', tray)

export default mount(tray ? TrayMenu : App, { target: document.getElementById('app')! })
