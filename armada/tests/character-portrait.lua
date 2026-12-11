local function noop() end
local now, combat, modelFile = 100, false, nil
local frames, timers, reports = {}, {}, {}
local model, mask, tap, lastCharacter
local shots = 0

UIParent = {
    GetWidth = function() return 1600 end,
    GetHeight = function() return 1000 end,
    IsVisible = function() return true end,
}
GetTime = function() return now end
InCombatLockdown = function() return combat end
UnitAffectingCombat = InCombatLockdown
C_Timer = { After = function(delay, run) timers[#timers + 1] = { at = now + delay, run = run } end }
C_EquipmentSet = { GetEquipmentSetIDs = function() return {} end }

local region = {}
function region:SetAllPoints(target) self.cover = target or self.parent end
function region:ClearAllPoints() self.point = nil end
function region:SetPoint(...) self.point = { ... } end
function region:SetSize(width, height) self.width, self.height = width, height end
function region:SetColorTexture(...) self.color = { ... } end

local function newRegion(parent, methods)
    return setmetatable({ parent = parent }, { __index = methods or region })
end

local frame = setmetatable({}, { __index = region })
function frame:SetScript(script, run) self.scripts[script] = run end
function frame:RegisterEvent(event) self.events[event] = true; return true end
frame.RegisterUnitEvent = frame.RegisterEvent
function frame:Show() self.shown = true end
function frame:Hide()
    if not self.shown then return end
    self.shown = false
    if self.scripts.OnHide then self.scripts.OnHide(self) end
end
function frame:CreateTexture()
    local texture = newRegion(self)
    self.textures[#self.textures + 1] = texture
    return texture
end
frame.SetFrameStrata, frame.SetFrameLevel, frame.SetIgnoreParentAlpha, frame.EnableMouse = noop, noop, noop, noop

CreateFrame = function(kind, _, parent)
    local f = newRegion(parent, frame)
    f.scripts, f.events, f.textures, f.shown = {}, {}, {}, true
    frames[#frames + 1] = f
    if kind == "PlayerModel" then
        model, mask = f, parent
        f.SetUnit = function(self, unit, _, native)
            assert(unit == "player" and native)
            self.unit = unit
            return true
        end
        f.GetModelFileID = function(self) return self.unit and modelFile end
        f.ClearModel = function(self) self.unit = nil end
        f.SetCamera = function(self, index) self.camera = index end
    end
    return f
end

local function event(name)
    for _, f in ipairs(frames) do
        if f.events[name] then f.scripts.OnEvent(f, name) end
    end
end

local function update(dt)
    now = now + dt
    local scheduled = timers
    timers = {}
    for _, t in ipairs(scheduled) do
        if t.at <= now then t.run() else timers[#timers + 1] = t end
    end
    if mask.shown then mask.scripts.OnUpdate(mask) end
end

local function screenshotToken()
    local codes = { ["100"] = 0, ["010"] = 1, ["001"] = 2, ["111"] = 3 }
    local token = 0
    for i = 1, 16 do
        local cell = mask.textures[i + 1]
        local anchor, parent, from, x, y = unpack(cell.point)
        assert(anchor == "TOPLEFT" and parent == mask and from == "TOP")
        assert(x == -210 + (i - 1) * 26.25 and y == -160)
        assert(cell.width == 26.25 and cell.height == 40 and cell.color[4] == 1)
        token = token + codes[table.concat(cell.color, "", 1, 3)] * 4 ^ (i - 1)
    end
    return token
end

Screenshot = function()
    assert(mask.shown and mask.cover == UIParent)
    assert(mask.textures[1].cover == mask and mask.textures[1].color[4] == 1)
    assert(model.unit == "player" and model.camera == 1)
    assert(model.point[1] == "TOP" and model.point[2] == mask and model.point[3] == "TOP")
    assert(model.point[4] == 0 and model.point[5] == -200 and model.width == 420 and model.height == 640)
    shots = shots + 1
end

local pad = { ns = {}, describe = function() return {} end, onLayout = noop, op = noop }
function pad.slotFor(ns, key)
    pad.ns[ns] = pad.ns[ns] or { byKey = {}, byCol = {}, next = 0 }
    local slots = pad.ns[ns]
    if slots.byKey[key] == nil then
        slots.byKey[key], slots.byCol[slots.next] = slots.next, key
        slots.next = slots.next + 1
    end
    return slots.byKey[key]
end
function pad.retain(ns, keep)
    local slots = pad.ns[ns]
    if not slots then return end
    for key, col in pairs(slots.byKey) do
        if not keep[key] then slots.byKey[key], slots.byCol[col] = nil, nil end
    end
end
function pad.secureRow(row, _, _, onClick) assert(row == "auracancel"); tap = onClick end

dofile("armada/assets/addons/WowCompanion/Safety.lua")
local wc = WowCompanion
wc.pad, wc.encode, wc.push = pad, function(doc) return doc end, noop
wc.pushThrottled = noop        -- c22: Sink's coalesced push (the harness sends at once)
wc.send = function(doc) if doc.type == "character" then lastCharacter = doc end end
wc.emit = function(doc)
    assert(doc.type == "character" and doc.v == "c22" and doc.c.portrait ~= nil)
    reports[#reports + 1] = doc.c.portrait
end

local addon = "armada/assets/addons/WowCompanionCharacter/"
local random, seeds = math.random, { 0xE4E4, 0xE4E3 }
math.random = function(...) return table.remove(seeds, 1) or random(...) end
for line in io.lines(addon .. "WowCompanionCharacter.toc") do
    if line:match("%.lua$") then dofile(addon .. line) end
end
math.random = random
assert(wc.character.emit(true))
local col = lastCharacter.c.grid.portrait
assert(lastCharacter.v == "c22" and type(col) == "number")
wc.character.collect.sets()
assert(wc.character.collect.grid().portrait == col)

tap(col)
assert(reports[1] == false and not mask.shown and shots == 0)
event("PLAYER_ENTERING_WORLD")
tap(col)
tap(col)
event("SCREENSHOT_SUCCEEDED")
update(0.5)
assert(#reports == 1 and shots == 0 and mask.shown)
modelFile = 42
update(0.1)
update(0.3)
assert(shots == 0)
update(0.02)
assert(shots == 1 and mask.shown and #reports == 1)
event("SCREENSHOT_SUCCEEDED")
event("SCREENSHOT_SUCCEEDED")
assert(#reports == 2 and reports[2].token == 0xE4E4E4E4 and reports[2].token == screenshotToken())
assert(not mask.shown and not model.unit)

local function assertFailed(run)
    local before = #reports
    run()
    assert(#reports == before + 1 and reports[#reports] == false and not mask.shown and not model.unit)
end
assertFailed(function()
    tap(col)
    update(0.1)
    update(0.3)
    update(0.02)
    assert(shots == 2 and screenshotToken() == reports[2].token + 1)
    event("SCREENSHOT_FAILED")
end)
assertFailed(function()
    tap(col)
    event("LOADING_SCREEN_ENABLED")
end)
assertFailed(function() tap(col) end)
event("LOADING_SCREEN_DISABLED")
assertFailed(function()
    tap(col)
    combat = true
    event("PLAYER_REGEN_DISABLED")
end)
assertFailed(function() tap(col) end)
combat = false
assertFailed(function()
    tap(col)
    update(4.1)
    event("SCREENSHOT_SUCCEEDED")
end)
assert(shots == 2)

assertFailed(function()
    tap(col)
    update(0.1)
    update(0.3)
    update(0.02)
    assert(shots == 3)
    update(4.1)
end)
assertFailed(function() tap(col) end)
local beforeLateEvent = #reports
event("SCREENSHOT_SUCCEEDED")
assert(#reports == beforeLateEvent and not mask.shown)

tap(col)
update(0.1)
update(0.3)
update(0.02)
assert(shots == 4 and mask.shown)
event("SCREENSHOT_SUCCEEDED")
assert(#reports == beforeLateEvent + 1 and reports[#reports].token == screenshotToken())

assertFailed(function()
    tap(col)
    event("PLAYER_LEAVING_WORLD")
end)
Screenshot, wc.captureCharacterPortrait = nil, nil
dofile(addon .. "Portrait.lua")
dofile(addon .. "Character.lua")
assert(wc.character.collect.grid().portrait == nil)

print("Character portrait tap, geometry, tokens, screenshot events, and cleanup passed.")
