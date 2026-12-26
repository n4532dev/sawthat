import { readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

const [from, to] = process.argv.slice(2)
const signature = readdirSync(from).find((file) => file.endsWith('-setup.exe.sig'))
if (!signature) throw new Error(`no signed installer in ${from}`)

const installer = signature.slice(0, -'.sig'.length)
const manifest = {
  version: installer.split('_')[1],
  pub_date: new Date().toISOString(),
  platforms: {
    'windows-x86_64': {
      signature: readFileSync(join(from, signature), 'utf8').trim(),
      url: `https://github.com/n4532dev/sawthat/releases/latest/download/${installer}`,
    },
  },
}
writeFileSync(join(to, 'latest.json'), JSON.stringify(manifest, null, 2) + '\n')
