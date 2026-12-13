-- Drive the packaged HUD event handler and inspect the actual encoded update.
local now, name, onEvent, packet = 0, nil, nil, nil
local timers = {}
local function noop() end
SlashCmdList = {}
GetTime = function() return now end
InCombatLockdown = function() return false end
C_Timer = { After = function(delay, callback) timers[delay] = callback end, NewTicker = noop }
CreateFrame = function()
    return {
        RegisterEvent = function(self, event)
            if event == "PLAYER_TARGET_CHANGED" then self.hud = true end
            return true
        end,
        RegisterUnitEvent = noop,
        SetScript = function(self, kind, handler)
            if self.hud and kind == "OnEvent" then onEvent = handler end
        end,
    }
end
issecretvalue = function(value) return value == "restricted" end
UnitExists = function(unit) return unit == "target" and name ~= nil end
UnitName = function(unit) if unit == "target" then return name end end
UnitLevel = function() return 7 end
UnitHealthMax = function() return 184 end

local root = "armada/assets/addons/WowCompanion/"
dofile(root .. "Safety.lua")
local wc = WowCompanion
wc.send, wc.push, wc.emit = function(json) packet = json end, noop, noop
dofile(root .. "ActionBar.lua")
onEvent(nil, "PLAYER_LOGIN")
timers[0]()
local function selectTarget(nextName)
    now, name, packet = now + 1, nextName, nil
    onEvent(nil, "PLAYER_TARGET_CHANGED")
    timers[0.1]()
    timers[0]()
    return assert(packet, wc.hudLastError or "missing HUD update")
end
local shown = selectTarget("Kobold Tunneler")
assert(shown:find('"target":{"hpMax":184,"level":7,"name":"Kobold Tunneler"}', 1, true))
local hidden = selectTarget("restricted")
assert(not hidden:find('"target":') and not hidden:find("restricted"))
assert(selectTarget("Scout"):find('"name":"Scout"', 1, true))
assert(not selectTarget(nil):find('"target":'))
print("Home tracks the selected target and clears unavailable names in HUD updates.")
