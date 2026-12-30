# changelog

## 0.4.0

**new**

- sign in to twitch and youtube instead of copying a stream key
- set the title, game, tags and who can watch in sawthat, for all platforms at once or for each on its own. the game can follow what you play
- one chat window for twitch, youtube, kick and rumble, with sending to twitch and youtube
- the chat window can lie over the game, where clicks go through it. viewers and recordings never see it
- webcam, chat, text and images on the stream, with a layout for wide and one for tall pictures. they can be changed while live, and recordings stay clean
- every platform can have its own shape, resolution, frame rate and quality
- closing the window while live asks whether to end the stream
- signing out of youtube also removes sawthat's access in your google account

## 0.3.0

**new**

- streaming to twitch, youtube, kick, tiktok, facebook, instagram, x, rumble and any other rtmp server, to several of them at the same time
- go live from the title bar, the tray menu or a hotkey, while clipping and recording keep running
- a stream that loses its connection comes back on its own, and the others carry on
- streams follow you from game to game. viewers of a game only stream see a black picture and hear no desktop sound in between
- a tall 9:16 picture for streams, cut from the middle of the game
- uploads to google drive, dropbox, webdav and s3, with a button on every video or on their own for new clips, recordings and exports
- videos can be deleted from the pc once the whole file has arrived. they go to the recycle bin
- automatic uploads can wait until the game is closed, and always wait for a stream to end
- stream keys and accounts are saved encrypted

**better**

- updates are not installed during a stream

**removed**

- the discord link in settings

## 0.2.1

**new**

- blacklist for games: remove a game from the list in settings and it is never used again until you restore it

**fixed**

- export folder directories: exports are saved in an `exported` folder inside the folder of their game, such as `recordings\rust\exported` or `clips\rust\exported`
- an exported recording is now listed under recordings instead of clips

## 0.2.0

**new**

- fullscreen player in the editor, press `f`
- transitions between clips, and fades at the start and end
- elements: text, pictures, boxes, circles, arrows and blur
- text can use any font installed on your pc

**better**

- playback no longer stops to seek at cuts
