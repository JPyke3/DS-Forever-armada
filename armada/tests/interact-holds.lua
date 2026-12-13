-- Run from the repository root with luajit armada/tests/interact-holds.lua.
local function noop() end
local time, timer, deleted = 0, nil, 0
local item = { itemID = 101, stackCount = 2, quality = 1, guid = "first" }
GetTime = function() return time end
InCombatLockdown = function() return false end
CreateFrame = function()
    return setmetatable({}, { __index = function() return noop end })
end
C_Timer = { NewTicker = noop, After = function(delay, run) if delay == 1 then timer = run end end }
ItemLocation = { CreateFromBagAndSlot = noop }
C_Item = { GetItemGUID = function() return item.guid end }
C_Container = { GetContainerItemInfo = function() return item end }
SlashCmdList = {}
dofile("armada/assets/addons/WowCompanion/Safety.lua")
local wc = WowCompanion
wc.emit, wc.send, wc.push = noop, noop, noop
local leased = true
wc.armadaPad = { leased = function() return leased end }
wc.bagsDestroy = function(b, s, id)
    assert(b == 0 and s == 1 and id == 101)
    deleted = deleted + 1
    return true
end
local file = assert(io.open("armada/assets/addons/WowCompanionInteract/Interact.lua"))
local loot, act, nav = assert(loadstring(file:read("*a") .. "\nreturn LOOT, ACT, N"))()
file:close()
loot.auto = noop
loot.full, loot.ms, loot.CS.on = true, "craft", true
nav.cur = "bag 0 1 101"
local function cur() return nav.cur end
local first, second = { bag=0, slots=4, items={} }, { bag=1, slots=32, items={} }
for i=1,3 do first.items[i] = {slot=i, id=100+i, count=1, quality=1} end
for i=1,25 do second.items[i] = {slot=i, id=200+i, count=1, quality=0} end
nav.zones = { nav.msZone({bags={first,second}}) }
nav.move("down")
assert(cur() == "bag 1 3 203")
nav.move("up")
nav.move("next")
assert(cur() == "bag 1 23 223")
nav.move("up")
assert(cur() == "bag 1 23 223")
nav.move("prev")
assert(cur() == "bag 0 1 101")
loot.rare = { bag=0, slot=1, id=101 }
nav.move("right")
nav.move("next")
assert(cur() == "bag 0 1 101")
loot.rare = nil
local function run(cmd)
    assert(cmd == "lootdel 0 1 101")
    act.lootdel(0, 1, 101)
end
local function hold()
    loot.msPad(true, cur, run)
    time = time + 1.2
end
local function release() loot.msPad(false, cur, run) end
hold()
assert(deleted == 0)
item.guid = "replacement"
release()
hold()
item.stackCount = 4
release()
hold()
wc.interruptSpace()
release()
hold()
leased = false
release()
leased = true
assert(deleted == 0)
hold()
assert(deleted == 0)
release()
release()
assert(deleted == 1)

local function offer()
    local space = { delete = true }
    loot.armTouch(space, nav.cur, function(name, cmd)
        assert(name == "isell" and cmd:match("^msdel %d+$"))
        return 8
    end)
    return space.confirm.token
end
local token = offer()
item.guid = "another"
assert(not act.msdel(token))
token = offer()
wc.interruptSpace()
assert(not act.msdel(token))
token = offer()
assert(loot.craftEnd("back"))
loot.full, loot.ms, loot.CS.on = true, "craft", true
nav.cur = "bag 0 1 101"
assert(not act.msdel(token))
item.quality = 3
token = offer()
assert(act.msdel(token) and loot.rare and deleted == 1)
assert(not act.msdel(token))
token = offer()
item.guid = "different-rare"
assert(not act.msdel(token))
assert(deleted == 1)
act.lootno()
item.quality = 1
token = offer()
assert(act.msdel(token))
assert(not act.msdel(token) and deleted == 2)

local abandoned = 0
nav.cur = "qfdel 101"
loot.qfOpen("game", 700, "An Offer")
local function abandon(cmd)
    assert(cmd == "qfdel 101")
    abandoned = abandoned + 1
end
loot.qfPad(true, cur, abandon)
local visit = loot.QF.n
wc.interruptSpace()
assert(loot.QF.n ~= visit)
assert(not act.qfdel(101, visit))
timer()
assert(abandoned == 0)
loot.qfPad(true, cur, abandon)
time = time + 1
timer()
assert(abandoned == 1)
loot.qfPad(false, cur, abandon)
assert(abandoned == 1)
print("Quest fill, item release, stack replacement, rare confirmation and interruption passed.")

-- A clipped room tooltip relays only the right axis while it holds the camera.
local scripts, axes, shown = {}, {}, false
CreateFrame = function()
    return {
        SetScript = function(_, k, f) scripts[k] = f end,
        Show = function() shown = true end,
        Hide = function() shown = false end,
        EnableGamePadStick = noop,
        IsGamePadStickEnabled = function() return true end,
    }
end
wc.emit = function(doc) if doc.type == "tipstick" then axes[#axes+1] = doc.y end end
nav.holding = false
assert(wc.tipStickHold(true) and shown)
assert(scripts.OnGamePadStick(nil, "Movement", 0, 1))
assert(not scripts.OnGamePadStick(nil, "Camera", 0, -0.8))
scripts.OnUpdate(nil, 0.1)
scripts.OnUpdate(nil, 0.1)
assert(#axes == 2 and axes[1] == 80 and axes[2] == 80)
scripts.OnGamePadStick(nil, "Camera", 0, 0)
scripts.OnUpdate(nil, 0.1)
scripts.OnUpdate(nil, 0.1)
assert(#axes == 3 and axes[3] == 0)
scripts.OnGamePadStick(nil, "Camera", 0, -1)
assert(not wc.tipStickHold(false) and not shown)
scripts.OnUpdate(nil, 0.1)
assert(#axes == 3)
print("Tooltip stick direction, repeat, neutral and release passed.")

local single = false
wc.padMap = { single = function() return single end }
assert(nav.fightPadMode() == "combat")
single = true
assert(nav.fightPadMode() == "room")

local buttonDown, rebound, poll = true, 0, nil
C_GamePad = {
    GetActiveDeviceID = function() return 1 end,
    GetDeviceMappedState = function() return { buttons = { buttonDown } } end,
}
SetOverrideBindingClick = function() rebound = rebound + 1 end
C_Timer.After = function(delay, run) if delay == 0.05 then poll = run end end
nav.holding, nav.padResuming = true, true
nav.check = noop
nav.resumeFightPad()
assert(nav.padResuming and rebound == 0 and poll)
assert(not nav.padBind("PAD1"))
buttonDown = false
poll()
assert(not nav.padResuming and rebound >= 8)
