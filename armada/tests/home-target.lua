local now, hud, packet, snapshots, sends = 0, nil, nil, 0, 0
local timers, barsPoll = {}, nil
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
    NewTicker = function(interval, callback)
        if interval == 0.1 and not barsPoll then barsPoll = callback end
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
wc.hudModelChanged()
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
expect('"player":{"available":false}', "a wholly unavailable live sample must explicitly clear the player vitals")
print("Home HUD packets report exact vitals, percentages, and model estimates and clear hidden targets.")

local keys, buttons = {"PADLSHOULDER", "PADRSHOULDER", "PADLTRIGGER", "PADRTRIGGER"}, {}
C_GamePad = {
    ButtonBindingToIndex = function(key)
        for index, value in ipairs(keys) do if value == key then return index - 1 end end
    end,
    GetDeviceMappedState = function() return {buttons = buttons} end,
}
local usable, swapped = true, false
GamepadSharedUtility = {InputBindingManager = {IsOnlyCoreBindingSetActive = function() return usable end}}
C_CVar = {GetCVarBool = function(name) return name == "GamepadSwapTargetModifiers" and swapped end}
local reported
wc.emit = function(doc)
    if doc.actionbar then reported = doc.actionbar.activeLayer end
end
wc.hudHidden = true
for _, step in ipairs({
    {{true, false, false, false}, false, true, "fr"},
    {{false, true, false, false}, false, true, "ho"},
    {{true, true, false, false}, true, true, "sc"},
    {{true, false, true, false}, true, true, "lt"},
    {{true, false, false, true}, true, true, "rt"},
    {{true, true, true, true}, true, true, "lr"},
    {{true, false, false, false}, true, true, "ho"},
    {{true, false, false, false}, true, false, "n"},
}) do
    buttons, swapped, usable = step[1], step[2], step[3]
    barsPoll()
    assert(reported == step[4], "hidden HUD reported the wrong layer")
end

local function widget()
    local frame = {}
    local methods = {
        Show = function(self) self.shown = true end,
        Hide = function(self) self.shown = false end,
        IsShown = function(self) return self.shown == true end,
        SetText = function(self, word) self.text = word end,
        SetAlpha = function(self, alpha) self.alpha = alpha end,
        CreateTexture = widget, CreateMaskTexture = widget, CreateFontString = widget,
    }
    for _, name in ipairs({
        "SetSize", "SetPoint", "ClearAllPoints", "SetAllPoints", "SetFont", "SetTextColor",
        "SetVertexColor", "SetColorTexture", "SetAtlas", "SetTexture", "SetTexCoord",
        "SetDesaturated", "SetRotation", "GetFont",
    }) do methods[name] = noop end
    return setmetatable(frame, {__index = methods})
end
local function action(slot)
    return {action = slot, IsEnabled = function() return true end}
end
local assistEnabled = false
local function fixed(atlas, enabled)
    return {
        IsEnabled = enabled or function() return true end,
        SpecialActionIcon = {
            IsShown = function() return true end,
            GetAtlas = function() return atlas end,
        },
    }
end
local active = {
    topBar = {actionButtons = {
        action(1), action(2), action(3), action(4),
        fixed("crosshair_interact_32"),
    }},
    friendlyTargetingBar = {actionButtons = {
        fixed("gamepad-targeting-left"),
        [7] = fixed("test-assist", function() return assistEnabled end),
    }},
    hostileTargetingBar = {actionButtons = {fixed("gamepad-targeting-last-hostile")}},
    shortcutsBar = {actionButtons = {fixed("gamepad-radial-icon-quests")}},
    leftBar = {actionButtons = {action(5)}},
}
GamepadMainActionBarFrame = {
    IsVisible = function() return true end,
    PageUnit = {actionBars = active},
}
C_ActionBar = {
    GetActionInfo = function(slot)
        if slot == 3 or slot == 4 then return "item", slot end
        return "spell", slot
    end,
    GetActionTexture = function(slot) return 100 + slot end,
    IsUsableAction = function(slot) return slot > 2, slot == 1 end,
    GetActionLossOfControlCooldownInfo = function(slot) return {isActive = slot == 2, duration = secret} end,
    IsAutoRepeatAction = function(slot) return slot == 5 end,
}
C_Spell = {
    IsSpellUsable = function() return false, false end,
    GetSpellLossOfControlCooldownInfo = function(id) return {isActive = id == 32} end,
}
C_Item = {GetItemCount = function(id) return id == 31 and 4 or (id == 3 and 0 or nil) end}
wc.padMapFightSpells = function() return {32}, {31} end
wc.padMap = {
    slotAt = function(_, _, p)
        if p == 5 then return {cf = {id = 32, i = 132}} end
        if p == 6 then return {cf = {t = "item", key = "i:31", i = 131}} end
        if p == 8 then return {cf = {t = "macro", mt = 3, i = 133}} end
    end,
    holdOn = function() return true end,
    holdAt = function(_, _, p)
        if p == 5 then return {t = "item", key = "i:31", i = 131} end
    end,
}
local nb = wc.nbar
CreateFrame = widget
nb.f = widget()
nb.f.layer, nb.f.btn = widget(), {}
for pos = 1, 8 do nb.f.btn[pos] = nb.button(nb.f, pos) end
nb.top.shown = true
buttons, swapped, usable = {}, false, true
nb.refresh()
assert(nb.f.btn[1].look == "mana" and nb.f.btn[2].look == "unusable")
assert(not nb.alertReady(2, {u = 1, cc = 1}), "a blocked spell cannot show a ready alert")
assert(nb.f.btn[2].top.ccText.text == "CC" and nb.f.btn[2].top.ccText:IsShown())
assert(nb.f.btn[3].count.text == "0" and nb.f.btn[3].look == "unusable")
assert(nb.f.btn[4].count.text == "")
fire("PLAYER_ENTER_COMBAT")
fire("START_AUTOREPEAT_SPELL")
nb.refresh()
local pulse = nb.f.btn[5].top.attackMark
assert(pulse:IsShown(), "the fixed Interact button pulses during auto attack")
local alpha = pulse.alpha
advance(0.2)
nb.tick(nb.POLL_S)
assert(pulse.alpha ~= alpha, "the attack highlight changes with time")
assert(not nb.f.btn[1].top.attackMark, "an unrelated spell must have no attack pulse")

buttons = {true}
nb.tick(nb.POLL_S)
assert(nb.shown[1].icon == "atlas:gamepad-targeting-left", "wings must refresh at the shoulder edge")
assert(nb.shown[7].kind == "empty" and not nb.f.btn[5].top.attackMark:IsShown())
assert(not nb.f.btn[2].top.ccText:IsShown())
buttons = {true, true}
nb.tick(nb.POLL_S)
assert(nb.shown[1].icon == "atlas:gamepad-radial-icon-quests")
buttons = {true, true, true}
nb.tick(nb.POLL_S)
assert(nb.shown[1].icon == 105 and nb.f.btn[1].top.attackMark:IsShown())
usable = false
nb.tick(nb.POLL_S)
assert(nb.shown[1].icon == 101 and not nb.f.btn[1].top.attackMark:IsShown())

buttons, usable, assistEnabled = {true}, true, true
nb.tick(nb.POLL_S)
assert(nb.shown[7].icon == "atlas:test-assist")
buttons = {}
InCombatLockdown = function() return true end
nb.tick(nb.POLL_S)
assert(nb.shown[5].icon == 132 and nb.f.btn[5].top.ccText:IsShown())
assert(not nb.f.btn[5].top.attackMark:IsShown(), "an unrelated combat override must replace the Interact pulse")
assert(nb.f.btn[5].hb:IsShown() and nb.f.btn[5].hb.count.text == "4")
assert(nb.shown[6].icon == 131 and nb.f.btn[6].count.text == "4")
assert(nb.shown[8].icon == 133 and nb.f.btn[8].count.text == "0")

fire("LOSS_OF_CONTROL_ADDED")
advance(0.5)
expect('"cc":1', "the log sends confirmed loss of control")
expect('"items":{"31":{"cnt":4}}', "the log sends assigned item counts")
expect('"cnt":0', "the log keeps empty item counts")
assert(not packet:find(tostring(secret), 1, true))
local friendly = active.friendlyTargetingBar
friendly.faceLeftButton = friendly.actionButtons[1]
friendly.actionButtons[3] = friendly.actionButtons[7]
friendly.actionButtons[7] = fixed("test-party")
local swappedActions = wc.collectActionBar().hud.L.fr
assert(swappedActions[3].targetPos == 7 and swappedActions[3].i == nil)
assert(swappedActions[7].targetPos == 3 and swappedActions[7].i == "atlas:test-party")
print("Wings report and draw shoulder layers, blocked spells, inventory counts, and attack feedback.")
