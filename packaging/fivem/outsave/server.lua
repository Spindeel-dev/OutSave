--- Saves a clip on the PC of one player, or of everyone with -1.
---@param player number server id
---@param name string? shown in the player's library
---@param delay number? seconds to keep recording first
local function clip(player, name, delay)
    TriggerClientEvent('outsave:clip', player, name, delay)
end
exports('clip', clip)

for event, name in pairs(Config.Events) do
    -- Opens the event only for this script. At most, players can save clips for themselves.
    RegisterNetEvent(event, function()
        local player = tonumber(source)
        if player and player > 0 then
            clip(player, name)
        end
    end)
end
