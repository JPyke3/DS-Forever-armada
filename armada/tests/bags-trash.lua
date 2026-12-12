local function noop() end
local spec, passed, hand, deleted
local ops = {}
local stack = { itemID = 101, quality = 1, stackCount = 3, hyperlink = "item:101" }
local guid = "stack-one"
GetTime = function() return 100 end
InCombatLockdown = function() return false end
local login, show = {}
ContainerFrameCombinedBags = {
    HookScript = function(_, event, run) if event == "OnShow" then show = run end end,
}
CreateFrame = function()
    local frame = {}
    function frame:RegisterEvent(event) if event == "PLAYER_LOGIN" then login[#login + 1] = self end end
    function frame:SetScript(event, run) if event == "OnEvent" then self.run = run end end
    return frame
end
C_Timer = { NewTicker = noop, After = noop }
ItemLocation = { CreateFromBagAndSlot = noop }
C_Item = { GetItemGUID = function() return guid end }
C_Container = {
    GetContainerItemID = function() return stack and stack.itemID end,
    GetContainerItemInfo = function() return stack end,
    GetContainerItemLink = function() return stack and stack.hyperlink end,
    PickupContainerItem = function() hand, stack = stack, hand end,
}
GetCursorInfo = function() if hand then return "item" end end
CursorHasItem = function() return hand ~= nil end
DeleteCursorItem = function()
    assert(hand and not deleted)
    deleted, hand = hand, nil
end

dofile("armada/assets/addons/WowCompanion/Safety.lua")
local wc = WowCompanion
wc.emit, wc.send, wc.push = noop, noop, noop
wc.pad = { op = function(row, _, handle) ops[row] = handle end }
wc.capture = {
    version = 25,
    take = function(_, guest) spec = guest; return true end,
    pass = function(_, keys) passed = keys[1]; return true end,
    state = function() return { holder = "bags" } end,
    release = function() return true end,
}
dofile("armada/assets/addons/WowCompanion/Bags.lua")
wc._bagsLayout = { { bag = 0, slots = 1 } }
local report = wc._bagsCtlDoc
for _, frame in ipairs(login) do frame.run(frame, "PLAYER_LOGIN") end
show()
assert(report().on and not report().trash and passed == "PAD2")
ops.bmvq(nil, 27)
ops.bmvq(nil, 11)
assert(report().trash and report().mode == "grid")
assert(not passed, "B must stay with the room in trash mode")
spec.press("PAD1", true)
ops.bagsort(nil, 7)
assert(report().mode == "destroy" and report().itemCount == 3)
spec.press("PAD1", false)
assert(not deleted and report().mode == "destroy", "an A held before the prompt must not confirm")
spec.press("PAD1", true)
spec.press("PAD2")
assert(report().trash and report().mode == "grid")
ops.bagsort(nil, 7)
spec.press("PAD1", false)
assert(not deleted and report().mode == "destroy", "reopening on the same stack requires a new press")
local column = report().confirmCol
ops.bagsort(nil, 7)
assert(not deleted and report().mode == "destroy", "the generic A tap cannot confirm")
guid = "replacement"
ops.bagsort(nil, column)
assert(not deleted and report().note == "moved", "same ID and count but a different stack")
spec.press("PAD1", true)
spec.press("PAD1", false)
assert(report().mode == "destroy" and report().trash)
spec.press("PAD1", false)
assert(not deleted, "a repeated release cannot confirm")
spec.press("PAD1", true)
spec.press("PAD1", true)
assert(not deleted, "no deletion on a press or repeat")
spec.press("PAD1", false)
assert(deleted and deleted.itemID == 101 and report().trash and report().mode == "grid")
spec.press("PAD2")
assert(not report().trash and report().on and passed == "PAD2")
print("Trash mode requires a fresh confirmation for the same stack and returns to the grid.")
