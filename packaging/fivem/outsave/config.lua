Config = {}

-- Clips that need no other script.
Config.Kills = true        -- you killed another player
Config.Deaths = true       -- another player killed you
Config.DeathsAlone = false -- you died without another player (fall, crash, NPC)

-- Names in the player's clip library (at most 40 characters).
Config.KillName = 'Kill'
Config.DeathName = 'Death'

-- Seconds to keep recording after it happened (0-15).
Config.Delay = 4

-- Server events of YOUR scripts that should save a clip for the player who sends them to the server.
-- The name is the event, the value is the clip's name.
Config.Events = {
    -- ['my_bankrobbery:success'] = 'Bank robbery',
}

-- /outsave tells the player whether OutSave is connected. false turns the command off.
Config.Command = 'outsave'
Config.Text = {
    ready = 'OutSave is connected and recording.',
    waiting = 'OutSave is connected, but not recording right now.',
    missing = 'OutSave not found. Start it and turn on Settings > Integrations > FiveM.',
}
