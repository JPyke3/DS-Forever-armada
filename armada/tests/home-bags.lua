local function noop() end
local now, combat, id = 100, false, 101
local ops, events = {}, {}
local holder, spec
GetTime = function() return now end
InCombatLockdown = function() return combat end
IsLoggedIn = function() return true end
GetCurrentKeyBoardFocus = noop
SlashCmdList = {}
CreateFrame = function() return setmetatable({}, { __index = function() return noop end }) end
C_Timer = { NewTicker = noop, After = noop }
C_Container = {
    GetContainerItemID = function(bag, slot) if bag == 2 and slot == 4 then return id end end,
    GetContainerItemLink = function() return "item:" .. id end,
}

dofile("armada/assets/addons/WowCompanion/Safety.lua")
local wc = WowCompanion
wc.send, wc.push = noop, noop
wc.emit = function(doc) events[#events + 1] = doc end
wc.pad = { op = function(row, _, handle, opts)
    ops[row] = handle
    if row == "bagsort" and opts.cols == 42 then return 36 end
end }
wc.capture = {
    version = 25,
    take = function(name, guest) assert(not holder); holder, spec = name, guest; return true end,
    state = function() return { holder = holder } end,
    release = function(name) assert(name == holder); holder, spec = nil, nil end,
}
wc.padMap = { armadaWorld = function() return true end }
wc.pauseRow = { armada = { row = "pause" } }
wc.armadaStick = { ready = function() return true end, sync = noop, sample = function() return 0, 0 end }
wc.tipOf = function(key, opts)
    assert(key == "bag 2 4 " .. id and opts.nw)
    return { key = key, lines = { { t = "Synthetic" } }, cmp = { { slot = 5, dn = 1, lines = { { t = "+5 Armor" } } } } }
end
dofile("armada/assets/addons/WowCompanion/Bags.lua")
dofile("armada/assets/addons/WowCompanionHub/Hub.lua")
local pad = wc.armadaPad
local home = wc.hub.armadaPadDoc().home
assert(home.row == "bagsort" and home.bags == 40 and home.tip == 41)
ops.bagsort(nil, home.bags)
assert(not holder, "no lease")
pad.renew()
holder = "bags"
ops.bagsort(nil, home.bags)
assert(holder == "bags" and not spec, "never take the Bags room's controller")
holder = nil
ops.bagsort(nil, home.bags)
assert(holder == "pad:armada" and events[#events].event == "homebags" and not pad.sticks())
spec.press("PAD4", true)
assert(events[#events].key == "PAD4")
ops.bagsort(nil, home.tip)
assert(pad.sticks() and pad.stick("left", 0, 1))
assert(not pad.stick("right", 0, 1) and events[#events].event == "tipup")
local n = #events
assert(not pad.stick("right", 0, 1) and #events == n)
now = now + 0.15
assert(not pad.stick("right", 0, -1) and events[#events].event == "tipdown")

ops.bmvq(nil, 27)
ops.bmvq(nil, 14)
ops.bagsort(nil, 12)
ops.bmv(nil, 3)
local reply = wc._bagsHomeTip()
assert(reply.bag == 2 and reply.slot == 4 and reply.id == id and reply.tip.cmp[1].dn == 1)
id = 102
assert(wc._bagsHomeTip().tip.key == "bag 2 4 102")
assert(not wc._bagsCtlDoc().on)
ops.bagsort(nil, home.bags)
assert(not pad.sticks() and pad.stick("right", 0, -1))
pad.close()
assert(not holder and events[#events].event == "released")
pad.room()
assert(not holder, "a room cannot claim the pad directly on two displays")
wc.padMap.single = function() return true end
pad.room()
assert(holder == "pad:armada" and events[#events].event == "touch")
assert(#spec.pass == 1 and spec.pass[1] == "PAD3", "Y must reach the map")
spec.press("PAD4", true)
assert(events[#events].key == "PAD4")
spec.press("PADRTRIGGER", true)
assert(events[#events].key == "PADRTRIGGER")
pad.close()
assert(not holder and events[#events].event == "released")
combat = true
ops.bagsort(nil, home.tip)
assert(not holder and not pad.sticks())
print("Home inspects the current slot, keeps movement free and returns the stick and buttons on close.")

combat = false
wc._bagsTipForget()
local items = {}
for bag = 0, 5 do
    for slot = 1, 40 do
        local index = bag * 40 + slot
        items[index] = { bag = bag, slot = slot, id = 1000 + index, count = 1 }
    end
end
C_Container.GetContainerItemID = function(bag, slot) return items[bag * 40 + slot].id end
C_Container.GetContainerItemLink = function(bag, slot) return "item:" .. C_Container.GetContainerItemID(bag, slot) end
wc.tipOf = function(key) return { key = key, lines = { { t = key } } } end
local function inspect(row)
    ops.bmvq(nil, 27)
    ops.bmvq(nil, 14)
    assert(wc._bagsHomeTipTap(row.bag, row.slot))
    assert(wc._bagsHomeTip().tip.key == "bag " .. row.bag .. " " .. row.slot .. " " .. row.id)
end
wc._bagsTipKeep(items)
for _, row in ipairs(items) do inspect(row) end
local reads = wc._bagsTipStats().reads
assert(wc._bagsTipStats().n == #items, "all six bags must stay cached")
wc._bagsTipKeep(items)
for _, row in ipairs(items) do inspect(row) end
assert(wc._bagsTipStats().reads == reads, "revisiting every page must reuse complete tooltips")
items[1].id = 2000
inspect(items[1])
assert(wc._bagsTipStats().n == #items, "replacing a stack must replace its cache entry")
items[2].count = 2
items[#items] = nil
wc._bagsTipKeep(items)
assert(wc._bagsTipStats().n == #items - 1)
inspect(items[2])
assert(wc._bagsTipStats().reads == reads + 2)
print("All current bag tooltips survive paging. Only changed and removed stacks are invalidated.")
