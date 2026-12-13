-- Drive the packaged HUD events and inspect the encoded packets.
local now, hud, packet, snapshots, sends = 0, nil, nil, 0, 0
local timers, tickers = {}, {}
local secret = 9049238
local units = {
    player = { name = "Nettle", level = 7, hp = 320, hpMax = 480, mp = 80, mpMax = 120, powerType = 0 },
    target = { name = "Kobold Tunneler", level = 6, hp = 94, hpMax = 184, mp = 0, mpMax = 60, powerType = 0 },
}
local estimate = { hp = 360.5, hpMax = 480, hpSrc = "model", mp = 95, mpMax = 120, mpSrc = "model" }
local function noop() end
SlashCmdList = {}
GetTime = function() return now end
InCombatLockdown = function() return false end
C_Timer = {
    After = function(delay, callback) timers[#timers + 1] = { at = now + delay, callback = callback } end,
    NewTicker = function(delay, callback)
        tickers[delay] = callback
        return { Cancel = noop }
    end,
}
CreateFrame = function()
    return {
        events = {},
        RegisterEvent = function(self, event) self.events[event] = true; return true end,
        RegisterUnitEvent = function(self, event, ...) self.events[event] = { ... }; return true end,
        SetScript = function(self, kind, handler)
            if self.events.PLAYER_TARGET_CHANGED and kind == "OnEvent" then
                self.dispatch = handler
                hud = self
            end
        end,
    }
end
issecretvalue = function(value) return value == secret or value == "restricted" end
UnitExists = function(unit) return units[unit] ~= nil end
local function read(key)
    return function(unit) return units[unit] and units[unit][key] end
end
local function readPower(key, mana)
    return function(unit, powerType)
        if unit == "player" and powerType == 0 and units.player.powerType ~= 0 then return mana end
        return units[unit] and units[unit][key]
    end
end
UnitName, UnitLevel = read("name"), read("level")
UnitHealth, UnitHealthMax, UnitHealthPercent = read("hp"), read("hpMax"), read("hpPct")
UnitPower, UnitPowerMax = readPower("mp", 95), readPower("mpMax", 120)
UnitPowerPercent, UnitPowerType = read("mpPct"), read("powerType")

local root = "armada/assets/addons/WowCompanion/"
dofile(root .. "Safety.lua")
local wc = WowCompanion
wc.send = function(json) packet, sends = json, sends + 1 end
wc.push, wc.emit = noop, noop
wc.vitals = function() return estimate end
wc.snapshot = function()
    snapshots = snapshots + 1
    return wc.encode({ type = "full", player = wc.collectPlayer() })
end
dofile(root .. "ActionBar.lua")

local function advance(seconds)
    local untilAt = now + seconds
    while true do
        local first
        for i, timer in ipairs(timers) do
            if timer.at <= untilAt and (not first or timer.at < timers[first].at) then first = i end
        end
        if not first then break end
        local timer = table.remove(timers, first)
        now = timer.at
        timer.callback()
    end
    now = untilAt
end

local function fire(event, unit)
    local registered = assert(hud.events[event], "missing HUD registration for " .. event)
    if type(registered) == "table" then
        for _, allowed in ipairs(registered) do
            if unit == allowed then hud:dispatch(event, unit); break end
        end
    else
        hud:dispatch(event, unit)
    end
    advance(0)
end

local function expect(snippet, message, json)
    assert((json or packet or ""):find(snippet, 1, true), message)
end

fire("PLAYER_LOGIN")
expect('"player":{"hp":320,"hpMax":480,"hpSrc":"unit","mp":80,"mpMax":120,"mpSrc":"unit","powerType":0}',
    "login HUD must encode exact player vitals")
expect('"target":{"hp":94,"hpMax":184,"hpSrc":"unit","level":6,"mp":0,"mpMax":60,"mpSrc":"unit","name":"Kobold Tunneler","powerType":0}',
    "login HUD must encode exact target vitals and zero power")

advance(0.125)
units.player.mp, units.target.hp = 43, 72
fire("UNIT_POWER_UPDATE", "player")
fire("UNIT_HEALTH", "target")
advance(0.25)
assert(sends == 1, "vitals updates must respect the HUD window")
advance(0.125)
assert(sends == 2, "the HUD must coalesce vitals updates and emit at the end of the window")
expect('"mp":43', "the HUD must send changed player power")
expect('"hp":72', "the HUD must send changed target health")

units.target.hp, units.target.hpPct, units.target.mp, units.target.mpPct = secret, 0.25, secret, 0.01
fire("UNIT_HEALTH", "target")
advance(0.5)
expect('"target":{"hp":25,"hpMax":100,"hpSrc":"pct","level":6,"mp":1,"mpMax":100,"mpSrc":"pct","name":"Kobold Tunneler","powerType":0}',
    "target percentages must carry the percent scale instead of the public maxima")

units.target = { name = "Kobold Tunneler", level = 6, hp = secret, hpMax = 211, mp = secret, mpMax = 0 }
fire("PLAYER_TARGET_CHANGED")
advance(0.5)
expect('"target":{"hpMax":211,"level":6,"mpMax":0,"mpSrc":"none","name":"Kobold Tunneler"}',
    "a different target with the same name must never inherit old vitals")
units.target.hpMax = 224
fire("UNIT_MAXHEALTH", "target")
advance(0.5)
expect('"target":{"hpMax":224', "the HUD must send a changed public maximum")
units.target.mpMax = 40
fire("UNIT_MAXPOWER", "target")
advance(0.5)
expect('"target":{"hpMax":224,"level":6,"mpMax":40,"name":"Kobold Tunneler"}',
    "a target with unreadable power can still report a public capacity")

units.player.hp, units.player.mp, units.player.mpMax, units.player.powerType = secret, 32, 100, 3
fire("UNIT_DISPLAYPOWER", "player")
advance(0.5)
expect('"player":{"hp":360.5000,"hpMax":480,"hpSrc":"model","mp":32,"mpMax":100,"mpSrc":"unit","powerType":3}',
    "player estimates must carry their source and not replace the active power pool with mana")
estimate.hp = 377
advance(1)
tickers[1]()
advance(0)
expect('"hp":377,"hpMax":480,"hpSrc":"model"', "the HUD must refresh a model change without a unit event")

units.player.mp = secret
fire("UNIT_POWER_UPDATE", "player")
advance(0.5)
expect('"player":{"hp":377,"hpMax":480,"hpSrc":"model","mpMax":100,"powerType":3}',
    "a hidden energy current must not be replaced by modeled mana")
units.player.powerType, units.player.mpMax = 0, 120
fire("UNIT_DISPLAYPOWER", "player")
advance(0.5)
expect('"mp":95,"mpMax":120,"mpSrc":"model","powerType":0', "the HUD must label modeled mana")

units.target.name = "restricted"
fire("PLAYER_TARGET_CHANGED")
advance(0.5)
assert(not packet:find('"target":', 1, true) and not packet:find("restricted", 1, true))
units.target = { name = "Scout", level = 7, hp = secret, hpMax = secret, hpPct = secret, mp = secret, mpMax = secret }
fire("PLAYER_TARGET_CHANGED")
advance(0.5)
expect('"target":{"level":7,"name":"Scout"}', "a visible target can have entirely unavailable vitals")
units.target = nil
fire("PLAYER_TARGET_CHANGED")
advance(0.5)
assert(not packet:find('"target":', 1, true))
assert(not packet:find(tostring(secret), 1, true))
assert(wc.encStats.secret == 0 and snapshots == 0, "HUD events must omit secrets and never trigger a Core snapshot")

local snapshot = wc.snapshot("heartbeat")
expect('"hpMax":480', "the Core snapshot keeps the public player maximum", snapshot)
expect('"powerMax":120', "the Core snapshot keeps the public player power maximum", snapshot)
expect('"hp":377,"hpMax":480,"hpSrc":"model"', "heartbeat must resend the HUD vitals")

units.player.hpPct = 0.625
fire("UNIT_HEALTH", "player")
advance(0.5)
expect('"hp":62.5000,"hpMax":100,"hpSrc":"pct"', "public percentages must take priority over modeled estimates")

estimate = nil
units.player = { name = "Nettle", level = 7, hp = secret, hpMax = secret, mp = secret, mpMax = secret, powerType = secret }
fire("UNIT_MAXHEALTH", "player")
advance(0.5)
expect('"player":false', "a wholly unavailable live sample must explicitly clear the player vitals")
print("Home HUD packets report exact vitals, percentages, and model estimates and clear hidden targets.")
