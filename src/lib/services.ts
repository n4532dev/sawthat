import type { Platform, Service } from './api'

export const serviceName: Record<Service, string> = {
  google: 'google drive',
  dropbox: 'dropbox',
  webdav: 'webdav',
  s3: 's3',
}

export const canSignIn = (platform: Platform) => platform === 'twitch' || platform === 'youtube'

const noAccess = (name: string) => `${name} has no sign in and no chat for apps like sawthat`

export const platforms: Record<Platform, { name: string; server: string; about: string; note?: string }> = {
  twitch: { name: 'twitch', server: 'rtmps://ingest.global-contribute.live-video.net:443/app', about: 'copy the primary stream key from your stream settings' },
  youtube: { name: 'youtube', server: 'rtmps://a.rtmps.youtube.com:443/live2', about: 'open go live in youtube studio and copy the stream key' },
  kick: { name: 'kick', server: 'rtmps://fa723fc1b171.global-contribute.live-video.net:443/app', about: 'copy the stream key from your creator dashboard. if it shows another server, use that one', note: 'kick has no sign in for apps like sawthat. the chat can be read here, but not answered' },
  tiktok: { name: 'tiktok', server: '', about: 'start a live in live center to get a server and key. tiktok only gives them to some accounts, and new ones for every live', note: noAccess('tiktok') },
  facebook: { name: 'facebook', server: 'rtmps://live-api-s.facebook.com:443/rtmp', about: 'choose streaming software in live producer and copy the stream key', note: noAccess('facebook') },
  instagram: { name: 'instagram', server: '', about: 'start a live video on the website to get a server and key, new ones for every live. it expects a tall picture', note: noAccess('instagram') },
  x: { name: 'x', server: '', about: 'create a source in media studio producer to get a server and key', note: noAccess('x') },
  rumble: { name: 'rumble', server: 'rtmp://rtmp.rumble.com/live', about: 'create a live stream and copy the server and key it shows' },
  custom: { name: 'custom', server: '', about: 'any server that takes rtmp or rtmps' },
}
