# ReClip for FiveM servers

Saves a clip on the player's PC when something worth keeping happens. Players without ReClip notice nothing.

## Install

1. Copy the `reclip` folder to your server's `resources`. Keep the name `reclip`.
2. Add `ensure reclip` to `server.cfg` and restart the server.
3. Each player turns on **Settings > Integrations > FiveM** in ReClip once, and can check it with `/reclip` in the chat.

Kills and deaths by other players work right away. Change that in `config.lua`.

## Your own scripts

```lua
-- server
exports.reclip:clip(source, 'Bank robbery')

-- client
exports.reclip:clip('Police chase')
exports.reclip:clip('Crash', 8) -- record 8 more seconds first (0-15)
```

Or without touching the other script, in `config.lua`:

```lua
Config.Events = {
    ['my_bankrobbery:success'] = 'Bank robbery', -- an event the player's game sends to the server
}
```

## Good to know

- Events close together become one clip. ReClip saves at most one every 15 seconds and 40 an hour.
- The clip's length is the player's own choice in ReClip.
- The server learns nothing about the clip and never gets it.
