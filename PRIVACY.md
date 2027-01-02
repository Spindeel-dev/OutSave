# OutSave privacy policy

Last updated: 2 January 2027

OutSave records your screen, game sound and, if you turn it on, your microphone and Discord.
**Your recordings stay on your PC. OutSave has no accounts, ads or analytics. It goes online only to look for updates, which you can turn off, and to send a clip to your Discord channel when you press Send.**

## What is saved on your PC

- Clips and screen recordings, in the folder chosen in Settings (by default `Videos\OutSave`, or `Videos\Reclip` if you used ReClip, the old name).
- A temporary replay buffer. It is overwritten all the time and only becomes a clip when you save one.
  The whole monitor is recorded, so a clip can show your desktop or messages if you switch away from the game.
- Settings, your list of games, favorites, thumbnails, game icons and a log for troubleshooting.

## What OutSave looks at

OutSave reads the names and window titles of open programs to notice when a game starts. This is not sent anywhere, except for the game's name if you turn on the Discord profile.

## Updates (on by default)

OutSave asks GitHub twice a day whether there is a new version, downloads it from OutSave's GitHub page and installs it when you aren't playing.
GitHub then sees your IP address and your OutSave version, as with any download, under
[GitHub's privacy statement](https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement). Nothing else is sent.
Turn it off in **Settings > General > Updates**. OutSave then goes online only when you press **Check now** or send a clip to Discord.
The Microsoft Store version is updated by the Store and never does this.

## Discord profile (off by default)

If you turn on **Settings > Integrations > Discord profile**, OutSave tells the Discord app on your PC, while it is recording:
that OutSave is running or that the screen is being recorded, when you started, and the game's name and icon
(you can turn both off). Discord loads the icons from its own server and from OutSave's GitHub page. It also adds a button that opens OutSave's download page, which you can turn off too. Discord shows this to people who can see your profile, under
[Discord's privacy policy](https://discord.com/privacy). Turn it off and the status disappears. The profile never includes clips.

## Discord channels (only when you press Send)

You can add channels of your Discord server in **Settings > Integrations > Discord channels**. When you add one, OutSave asks Discord whether the address works.
When you press **Send** in the Share window, OutSave uploads that clip, its name and your message to the channel you picked.
Everyone who can see the channel sees them, under [Discord's privacy policy](https://discord.com/privacy). To take a clip back, delete the message in Discord.
The channel's address is kept in OutSave's settings file. Anyone who has it can post in the channel, so don't share that file.

## FiveM (off by default)

If you turn on **Settings > Integrations > FiveM**, the FiveM server you are playing on can ask OutSave to save a clip and give it a name.
OutSave accepts this only from your own PC (127.0.0.1, port 47650) and only while it records FiveM. The clip is saved on your PC and not sent to the server.
The answer says only whether the clip will be saved, why not, and your OutSave version.

## Counter-Strike 2 (off by default)

If you turn on **Settings > Integrations > Counter-Strike 2**, OutSave puts a small settings file (`gamestate_integration_outsave.cfg`) in the CS2 folder.
CS2 then tells OutSave, only on your own PC, the map, the round, your Steam ID, your health and your kills in the round. OutSave uses this to save clips, keeps none of it
apart from the number of kills and the map in the clip's name, and sends it nowhere. Turning it off or uninstalling OutSave removes the file.

## Stream Deck

The plugin talks only to the Stream Deck app and OutSave on your PC.

## Deleting your data

Delete clips in the app or in the folder itself. Clips in OutSave's Trash are removed for good after 30 days.
The uninstaller asks whether to remove settings and thumbnails too. The Microsoft Store version removes them by itself.
Your clips stay until you delete them.

## Sharing

A clip leaves your PC only if you share it yourself: with **Send** in OutSave, or in another app or website.

## Contact

Open an issue on OutSave's GitHub page.
