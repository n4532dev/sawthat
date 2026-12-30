# sawthat

free game recorder for windows. press a key and the last moments of your game are saved as a clip, or record whole sessions.

[![watch the sawthat showcase](showcase/sawthat-thumbnail.jpg)](https://www.youtube.com/watch?v=_kbl-NrDq-g)

[watch the showcase on youtube](https://www.youtube.com/watch?v=_kbl-NrDq-g)

## what it does

- **clips:** keeps the last 10 seconds to 20 minutes ready, in memory or on disk, and saves them with a hotkey
- **recordings:** starts by itself when a game opens, or only when you say so
- **finds your games:** steam, epic, riot, gog, battle.net and xbox, and you can add anything it misses or blacklist what it should never use
- **only the game:** captures the game window and leaves everything else out, or takes the full screen
- **separate audio tracks:** game, chat and mic each get their own, and you can add other apps and devices
- **audio filters:** noise removal, noise gate, compressor, auto gain and more for every source, plus echo removal for your mic
- **editor:** split, cut, crop to 9:16, 1:1, 4:5 or 16:9, set the volume of each track, and export under a size limit such as 10 mb
- **transitions:** crossfade, fades through black or white, zoom, slides, covers, wipes, circles, doors and more between cuts, plus a fade at the start and end
- **elements:** put text in any font on your pc, pictures, boxes, circles, arrows and blur on the video, and choose when each one shows
- **fullscreen:** watch the edited video in a plain player before you export it
- **streaming:** go live on twitch, youtube, kick, tiktok, facebook, instagram, x, rumble or your own rtmp server, on as many at once as your upload can take, while clipping and recording keep running
- **on the stream:** put your webcam, the chat, text and images on the picture, and give every platform its own shape and quality
- **chat:** twitch, youtube, kick and rumble together in one window, which can also lie over your game
- **uploads:** send videos to google drive, dropbox, webdav or s3 with one click or on their own, and delete them from your pc afterwards
- **quality:** up to 4k and 144 fps, in h.264, h.265 or av1, encoded on nvidia, amd or intel graphics cards

## install

download the installer from [releases](../../releases) and run it. needs windows 10 (2004 or newer) or 11.

the installer is not signed, so windows may warn you before it opens.

the last page of the installer has a checkbox for a programs shortcut, on by default, and one for a desktop shortcut, off by default. both can be added or removed later in settings.

clipping is on from the start and recording is off. both can be changed in settings.

## updates

sawthat looks for a new version on github when its window opens and every few hours while it stays open. when there is one, you can update right away or leave it for later and find it again in settings. updating saves a running recording, installs the new version and opens sawthat again.

## default hotkeys

| key | action |
| --- | --- |
| f8 | save clip |
| ctrl+f8 | clipping on or off |
| f9 | start or stop recording |
| ctrl+f9 | recording on or off |

streaming has no hotkey until you set one, so you never go live by accident.

## streaming

add your platforms under settings, streaming. what works depends on what each one lets apps do:

| platform | connect with | title and game | chat |
| --- | --- | --- | --- |
| twitch | sign in or stream key | both, with a sign in | read and write, with a sign in |
| youtube | sign in or stream key | title, with a sign in | read and write, with a sign in |
| kick | stream key | - | read, by channel name |
| rumble | stream key | - | read, with your live stream api address |
| tiktok, instagram, facebook, x | stream key | - | - |

"get your key" opens the right page for a key. tiktok, instagram and x also give you a server address, and tiktok and instagram give you new ones for every live. youtube needs live streaming turned on for your channel first, which can take a day.

your upload has to carry the chosen quality once for every platform. they share one picture unless you give one its own, such as a tall one for tiktok next to a wide one for twitch, and every different picture is encoded separately. when one connection drops, sawthat keeps the others going and connects that one again by itself.

"arrange" puts your webcam, the chat, text and images on the stream. wide and tall pictures each have their own layout, and recordings and clips stay clean.

the chat window is hidden from captures. laid over the game it stays on top and lets clicks through, which needs the game to run borderless or windowed. kick has no official way to read a chat without a server, so sawthat reads the same feed as its website, and that can stop working when kick changes it.

with the area set to game, viewers only ever see the game. they get a black picture while no game is open.

## uploads

connect an account under settings, uploads. videos land in a `sawthat` folder, sorted like on your pc. interrupted uploads continue, and unfinished ones start again the next time sawthat opens.

a video is only deleted from your pc when the service has confirmed the size of the whole file, and it goes to the recycle bin. it also leaves the library.

## where things are

- videos: `Videos\sawthat`, can be changed in settings
- exports: an `exported` folder next to the videos of the same game, such as `recordings\rust\exported`
- settings, library and previews: `%LOCALAPPDATA%\app.sawthat.desktop`
- stream keys and accounts: `accounts.dat` in the same folder, encrypted so only your windows user can read it

each video holds the full mix as its first audio track, followed by each separate track when those are on. filters are applied while recording, so the original sound is not kept.

## build it yourself

needs node 20, rust with the msvc toolchain, and the ffmpeg files described below.

```
npm install
npm run app
```

- `build.bat` builds a ready to run copy into `bin` and the installer into `bin/installer`
- `npm run package` builds only the installer, into `src-tauri/target/release/bundle/nsis`
- `npm run check` checks the ui
- `cargo test` in `src-tauri` runs the tests

the ignored tests need a gpu and a desktop. they read `SAWTHAT_TEST_DIR`, `SAWTHAT_SYNC_VIDEO` and `SAWTHAT_TEST_VIDEO`, and the filter ones read `SAWTHAT_SPEECH`, `SAWTHAT_SPEAKERS` and `SAWTHAT_VOICE`.

a debug build reads `SAWTHAT_DATA`, which points it at another folder for settings and library data.

### sign ins

google drive, youtube, dropbox and twitch only work in builds that have an app id from each service. stream keys, webdav and s3 need nothing. put the ids in `src-tauri/.env`, which stays out of version control, and build again:

```
SAWTHAT_GOOGLE_ID=
SAWTHAT_GOOGLE_SECRET=
SAWTHAT_DROPBOX_ID=
SAWTHAT_TWITCH_ID=
```

- **google:** in the [cloud console](https://console.cloud.google.com), turn on the google drive api, add the `drive.file` scope to the consent screen and make a client of the type desktop app. publish the consent screen, because accounts are signed out after 7 days while it is in testing
- **youtube:** uses the same google client. turn on the youtube data api v3 in that project and add the `youtube` scope to the consent screen. a project gets 10,000 units a day for all its users together, and reading a chat takes 5 of them every 5 to 15 seconds, so ask google for more before many people use it
- **dropbox:** in the [app console](https://www.dropbox.com/developers/apps), make a scoped app named `sawthat` with app folder access, turn on `files.content.write` and add the redirect uri `http://localhost:47813`. the id is the app key
- **twitch:** in the [developer console](https://dev.twitch.tv/console/apps), register an app with the redirect url `http://localhost:47813`, the category broadcaster suite and the client type public. only the client id is needed

### releasing an update

1. raise `version` in `src-tauri/Cargo.toml`
2. run `build.bat`
3. make a github release and attach the setup file and `latest.json` from `bin/installer`, without renaming them

installed copies only accept updates signed with the key that belongs to `pubkey` in `src-tauri/tauri.conf.json`. `build.bat` reads that key from `%USERPROFILE%\.tauri\sawthat.key`. without it the build still works, but there is no `latest.json` and it cannot be used as an update. a fork needs its own key from `npx tauri signer generate` and its own address under `endpoints` and in `scripts/manifest.js`.

### ffmpeg

the libraries are too big for version control. put a shared 64 bit gpl build with avcodec 63 here:

```
src-tauri/vendor/ffmpeg/bin        *.dll and ffmpeg.exe
src-tauri/vendor/ffmpeg/lib        avcodec.lib avformat.lib avutil.lib
src-tauri/vendor/ffmpeg/include    libav* headers
src-tauri/vendor/ffmpeg/LICENSE.txt
```

sawthat comes with ffmpeg `N-126168-gb16b5f2a01-20260815`, which is under the gpl v3.0. its source is at [ffmpeg.org](https://ffmpeg.org).

## links

[noahdev.top](https://noahdev.top) - [github](https://github.com/n4532dev)

## license

copyright (c) 2026 noah

sawthat is free software under the [gnu general public license v3.0](LICENSE). it comes with no warranty.

additional term under section 7(b) of the license: copies and modified versions must keep the credit "sawthat by noah" in the readme and in the legal notices the app shows in its settings.
