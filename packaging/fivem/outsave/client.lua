local RESOURCE = GetCurrentResourceName()
local lastVictim = {}
local diedAt = -100000

--- Asks OutSave on this player's PC to save a clip. Does nothing if they don't use it.
---@param name string? shown in the player's library
---@param delay number? seconds to keep recording first
local function clip(name, delay)
    SendNUIMessage({ action = 'clip', reason = tostring(name or ''), delay = tonumber(delay) or Config.Delay })
end
exports('clip', clip)

RegisterNetEvent('outsave:clip', function(name, delay)
    clip(name, delay)
end)

local function driver(entity)
    if entity ~= 0 and IsEntityAVehicle(entity) then
        return GetPedInVehicleSeat(entity, -1)
    end
    return entity
end

AddEventHandler('gameEventTriggered', function(name, args)
    if name ~= 'CEventNetworkEntityDamage' then return end
    local victim, attacker = args[1], args[2]
    if not victim or not DoesEntityExist(victim) or not IsEntityAPed(victim) or not IsPedAPlayer(victim) then return end
    -- The "was it fatal" position differs between game builds, so the ped itself is checked too.
    if not (args[6] == 1 or args[6] == true or IsPedDeadOrDying(victim, true) or GetEntityHealth(victim) <= 0) then return end

    local me = PlayerPedId()
    local killer = driver(attacker or 0)
    local now = GetGameTimer()
    if victim == me then
        -- Ambulance scripts can kill and revive the ped a few times in a row.
        if now - diedAt < 10000 then return end
        diedAt = now
        local byPlayer = killer ~= 0 and killer ~= me and DoesEntityExist(killer) and IsPedAPlayer(killer)
        if byPlayer and Config.Deaths or not byPlayer and Config.DeathsAlone then
            clip(Config.DeathName)
        end
    elseif killer == me and Config.Kills then
        local id = NetworkGetPlayerIndexFromPed(victim)
        if now - (lastVictim[id] or -100000) < 10000 then return end
        lastVictim[id] = now
        clip(Config.KillName)
    end
end)

if Config.Command then
    RegisterCommand(Config.Command, function()
        SendNUIMessage({ action = 'ping' })
    end, false)

    RegisterNUICallback('state', function(data, cb)
        cb('ok')
        local text = Config.Text[data.state]
        if text then
            TriggerEvent('chat:addMessage', { args = { 'OutSave', text } })
            print(('[%s] %s %s'):format(RESOURCE, text, data.why or ''))
        end
    end)
end
