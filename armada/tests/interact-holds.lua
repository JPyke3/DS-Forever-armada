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
wc.armadaPad = { leased = function() return true end }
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
wc.interruptSpace()
timer()
assert(abandoned == 0)
loot.qfPad(true, cur, abandon)
time = time + 1
timer()
assert(abandoned == 1)
loot.qfPad(false, cur, abandon)
assert(abandoned == 1)
print("Quest fill, item release, stack replacement, rare confirmation and interruption passed.")
