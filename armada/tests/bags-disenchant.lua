local function noop() end
local spec, clicked, combat, loot, now = nil, nil, false, false, 100
local ops, cells, timers, taken = {}, {}, {}, 0
local items = {
    { itemID = 101, quality = 2, stackCount = 1, guid = "boots" },
    { itemID = 102, quality = 3, stackCount = 1, guid = "cloak" },
}
GetTime = function() return now end
InCombatLockdown = function() return combat end
CreateFrame = function() return { RegisterEvent = noop, SetScript = noop } end
C_Timer = { NewTicker = noop, After = function(delay, cb)
    if delay > 0 then timers[#timers + 1] = { at = now + delay, run = cb } end
end }
local function advance(seconds)
    now = now + seconds
    for i = #timers, 1, -1 do
        if timers[i].at <= now then table.remove(timers, i).run() end
    end
end
C_SpellBook = { ContainsAnyDisenchantSpell = function() return true end }
ItemLocation = { CreateFromBagAndSlot = function(_, _, slot) return slot end }
C_Item = {
    GetItemGUID = function(slot) return items[slot].guid end,
    GetItemInfoInstant = function(id) return id, "Armor", "Leather", "INVTYPE_FEET", 1, 4 end,
}
C_Container = {
    GetContainerNumSlots = function() return 2 end,
    GetContainerItemID = function(_, s) return items[s] and items[s].itemID end,
    GetContainerItemInfo = function(_, s) return items[s] end,
}
GetNumLootItems = function() return loot and 1 or 0 end
GetLootSlotInfo = function() return 12, "Dust", 3, nil, 1, false end
LootSlot = function(s) assert(s == 1 and loot); taken = taken + 1 end

dofile("armada/assets/addons/WowCompanion/Safety.lua")
local wc = WowCompanion
wc.emit, wc.send, wc.push = noop, noop, noop
wc.pad = {
    op = function(row, _, run, opts)
        if row == "bmvq" then assert(opts and opts.cols == 60) end
        ops[row] = run
    end,
    secureRow = function(row, _, setup, after)
        if row ~= "binv" then return end
        clicked = after
        for col = 20, 38 do
            local btn = { SetAttribute = function(self, k, v) self[k] = v end,
                          HookScript = function(self, k, f) self[k] = f end }
            cells[col] = btn
            setup(btn, col)
        end
    end,
}
wc.capture = {
    version = 25, take = function(_, guest) spec = guest; return true end,
    pass = function() return true end, state = function() return { holder = "bags" } end,
    lootPop = function() error("unexpected second loot window") end,
}
dofile("armada/assets/addons/WowCompanion/Bags.lua")
wc._bagsLayout = { { bag = 0, slots = 2 } }
local report, event = wc._bagsCtlDoc, wc._de.event
local function tap(col) assert(col); ops.bmvq(nil, col) end
local function cast(slot)
    local ctl = report()
    local u = ctl.use
    assert(u.seq == ctl.seq and u.bag == 0 and u.slot == slot and u.id == items[slot].itemID)
    local btn = cells[u.cell]
    btn.PreClick(btn, "LeftButton", true)
    btn.PreClick(btn, "LeftButton", false)
    assert(btn.spell == 13262 and btn["target-slot"] == slot)
    clicked(u.cell)
    event("UNIT_SPELLCAST_START", "player", "cast", 13262)
    assert(report().bulk.stop and report().bulk.cast.s == slot)
    items[slot].isLocked = true
    event("UNIT_SPELLCAST_SUCCEEDED", "player", "cast", 13262)
    loot = true
    assert(spec.lootPass() == "own")
    event("LOOT_OPENED", false)
    return report().bulk.lw.col
end
tap(29)
ops.bagsort(nil, 16)
assert(report().mode == "bulk" and #report().bulk.list == 2)
tap(31)
assert(not report().use, "generic touch A cannot disenchant")
local old = report().bulk.col
spec.press("PAD3", true)
spec.press("PADDDOWN")
assert(report().bulk.xh and report().bulk.xs == 1 and report().bulk.sel == 1)
spec.press("PAD3", false)
assert(not report().bulk.xh and not report().use)
tap(old)
assert(not report().use, "a delayed tap must not follow a new report")
local col = report().bulk.col
items[1].guid = "replacement"
tap(col)
assert(not report().use, "a same-ID replacement cannot inherit a press")
col = report().bulk.col
tap(col)
local seq = report().seq
tap(col)
assert(report().seq == seq and not report().bulk.col)
local take = cast(1)
assert(report().bulk.list[1].id == 102 and not report().bulk.col)
tap(take)
tap(take)
assert(taken == 1 and not report().bulk.nxt)
loot = false
event("LOOT_SLOT_CLEARED")
advance(0.2)
assert(not report().bulk.lw and not report().bulk.loot)
tap(take)
assert(not report().bulk.nxt and not report().bulk.ask, "late Loot All must not activate the next item")
tap(report().bulk.col)
assert(report().bulk.nxt and report().use.seq == seq)
event("LOOT_CLOSED")
items[1] = nil
assert(report().bulk.ask.id == 102 and not report().bulk.nxt and report().use.seq == seq)
local yes = report().bulk.col
spec.press("PAD2")
tap(yes)
assert(not report().bulk.ask and report().use.seq == seq, "cancelled prompt cannot be accepted")
spec.press("PAD1", true)
spec.press("PAD1", true)
assert(report().bulk.ask.id == 102 and report().use.seq == seq, "holding A cannot confirm")
spec.press("PAD1", false)
tap(report().bulk.col)
take = cast(2)
assert(#report().bulk.list == 0)
tap(take)
assert(taken == 2, "the final item still has loot")
loot = false
event("LOOT_SLOT_CLEARED")
event("LOOT_CLOSED")
assert(not report().bulk.lw and not report().bulk.nxt)
spec.press("PAD2")
assert(report().mode == "grid")
items[1] = { itemID = 103, quality = 2, stackCount = 1, guid = "belt" }
ops.bagsort(nil, 16)
col = report().bulk.col
combat = true
tap(col)
combat = false
assert(report().use.seq ~= report().seq)
tap(report().bulk.col)
local request = report().use
assert(request.seq == report().seq)
items[1].guid = "another belt"
cells[request.cell].PreClick()
assert(not cells[request.cell].spell, "same-ID replacement after the press must void the secure cell")
clicked(request.cell)
assert(report().note == "de-moved" and not report().bulk.pending)
items[2] = { itemID = 104, quality = 2, stackCount = 1, guid = "gloves" }
spec.press("PAD1", true)
local third = cast(1)
spec.press("PAD1", true)
assert(taken == 2 and third, "holding the cast press cannot also take loot")
spec.press("PAD1", false)
spec.press("PAD1", true)
spec.press("PAD1", false)
assert(taken == 3)
loot = false
event("LOOT_SLOT_CLEARED")
tap(report().bulk.col)
assert(report().bulk.nxt)
local previous = report().use.seq
items[2].guid = "new gloves"
event("LOOT_CLOSED")
assert(report().use.seq == previous and not report().bulk.nxt, "queued press cannot follow a replacement")
event("LOOT_OPENED", false)
tap(report().bulk.col)
assert(report().bulk.nxt)
event("LOOT_OPENED", false)
event("LOOT_CLOSED")
assert(report().use.seq == previous, "another loot window cannot release a waiting press")
event("LOOT_OPENED", false)
tap(report().bulk.col)
assert(report().bulk.nxt)
advance(2.1)
event("LOOT_CLOSED")
assert(report().use.seq == previous and not report().bulk.nxt, "a stale window cannot start a cast")
items[2].guid = nil
assert(not report().bulk.col)
spec.press("PAD1", true)
spec.press("PAD1", false)
assert(report().use.seq == previous, "a missing item identity must block controller actions too")
advance(2)
items[2].guid = "new gloves"
assert(report().bulk.col)
items[2].guid = "other gloves"
spec.press("PAD1", true)
spec.press("PAD1", false)
assert(report().use.seq == previous, "a controller press must use the last displayed item")
spec.press("PAD1", true)
assert(report().bulk.pending)
spec.press("PAD2")
spec.press("PAD1", false)
assert(report().mode == "grid" and not report().pick, "releasing after close must not pick up an item")
print("Disenchant checks target identity, holds X, separates loot and confirms the next item once.")
