# changelog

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
