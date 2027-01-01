# OutSave for FiveM servers

Saves a clip on the player's PC when something worth keeping happens. Players without OutSave notice nothing.

## Install

1. Copy the `outsave` folder to your server's `resources`. Keep the name `outsave`.
2. Add `ensure outsave` to `server.cfg` and restart the server.
3. Each player turns on **Settings > Integrations > FiveM** in OutSave once, and can check it with `/outsave` in the chat.

Kills and deaths by other players work right away. Change that in `config.lua`.

## Your own scripts

```lua
-- server
exports.outsave:clip(source, 'Bank robbery')

-- client
exports.outsave:clip('Police chase')
exports.outsave:clip('Crash', 8) -- record 8 more seconds first (0-15)
```

Or without touching the other script, in `config.lua`:

```lua
Config.Events = {
    ['my_bankrobbery:success'] = 'Bank robbery', -- an event the player's game sends to the server
}
```

## Good to know

- Events close together become one clip. OutSave saves at most one every 15 seconds and 40 an hour.
- The clip's length is the player's own choice in OutSave.
- The server learns nothing about the clip and never gets it.
