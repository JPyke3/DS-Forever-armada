local function noop() end
local now, holder, column = 0, nil, -1
local ops, placed, picked = {}, {}, nil
local expire
C_Timer = { After = function(_, run) expire = run end }
GetTime = function() return now end
InCombatLockdown = function() return false end
CreateFrame = function() return { SetScript = noop, RegisterEvent = noop } end
C_SpellBook = {
    GetNumSpellBookSkillLines = function() return 1 end,
    GetSpellBookSkillLineInfo = function() return { itemIndexOffset = 0, numSpellBookItems = 2 } end,
    GetSpellBookItemInfo = function(i)
        return { itemType = 1, spellID = 330 + i, actionID = 330 + i, name = "Spell " .. i }
    end,
}
dofile("armada/assets/addons/WowCompanion/Safety.lua")
local wc = WowCompanion
local encode = wc.encode
local last
wc.encode, wc.send, wc.push = function(doc) return doc end, function(doc) last = doc.ctl end, noop
wc.pad = {
    slotFor = function() column = column + 1; return column end,
    op = function(row, _, handler) ops[row] = handler end,
}
wc.capture = {
    version = 1, state = function() return { holder = holder } end,
    take = function(who) holder = who; return true end, release = function() holder = nil end,
}
wc.castBarSlots = 8
wc.castBar = { show = function() return true end }
wc.castBarPick = function(slot) picked = slot end
wc.castBarWants = function() return picked ~= nil end
wc.castBarSpell = function(id) assert(picked); placed[picked], picked = id, nil; return true end
dofile("armada/assets/addons/WowCompanionSpells/Book.lua")
local numbers = wc.spellsPadNumbers({331, 332})
local function guard()
    ops.spells("suggest")
    assert(last.note == "armada-ready" and last.mapRev == wc.spellsWinCols.mapRev and last.guard > 0)
    return last.guard
end
local function start(id)
    guard()
    ops.spells("vb0")
    ops.spells("vo" .. numbers[id])
    assert(last.mode == "bind" and last.bind == id and holder == "spells")
end
local function tab()
    guard()
    ops.spells("vo9")
    assert(last.mode == "bind" and last.bcb == 1)
end

holder = "pad:armada"
wc.armadaPad = { clear = function() holder = nil end }
start(331)
assert(last.armadaCapture)
print("Binding took control from Armada's gamepad navigation.")
tab()
local ticket = guard()
wc._spellsBook.press("PAD2")
assert(last.mode == "book")
ops.spells("vo7")
assert(last.armadaAck == ticket and last.note == "armada-refused")
assert(not picked and not next(placed))

start(332)
tab()
ticket = guard()
now = now + 3
ops.spells("vo8")
assert(last.armadaAck == ticket and last.note == "armada-refused")
assert(not picked and not next(placed))

guard()
holder = "bags"
ops.spells("vo2")
assert(not picked and not next(placed))
holder = "spells"

guard()
WowCompanionSpellsDB = { castBarTab = false }
ops.spells("vo2")
assert(last.note == "bind-cb-on" and not picked and not next(placed))
WowCompanionSpellsDB.castBarTab = true

ticket = guard()
ops.spells("vo8")
assert(last.armadaAck == ticket and last.note == "castbar-placed" and placed[8] == 332 and not picked)
print("Book refused cancelled, expired, wrong-room and disabled-bar taps, then placed the selected spell in slot 8.")

local capture = last.armadaCapture
wc._spellsBook.press("PADDLEFT")
assert(last.sel == 331 and last.armadaCapture == capture)
ticket = guard()
ops.spells("vo0")
assert(holder == nil and last.on == false and not last.armadaCapture and last.armadaAck == ticket)
print("Leaving the Spellbook released the touch capture.")

local one_shot = false
wc.padTabCtl = {
    srPick = function() one_shot = true end,
    srDrop = function() one_shot = false end,
    srWants = function() return one_shot end,
}
guard()
ops.padtab(nil, 39)
ops.padtab(nil, 27)
assert(picked == 7)
expire()
ops.spells("vb0")
ops.spells("vo" .. numbers[331])
assert(not picked and placed[7] == 331)
print("The Android slot picker remains usable after an abandoned Armada request.")

-- Drive the actual capture callback and the two-column touch protocol against
-- the same map, including a slot changed while the question was open.
local keys, writes, buttons = {}, {}, {}
local combat, failed = false, false
InCombatLockdown = function() return combat end
GetGamePadState = function() return { buttons = buttons } end
C_GamePad = { ButtonBindingToIndex = function(key) return key == "PADLTRIGGER" and 0 or 1 end }
wc.capture.version = 25
wc.capture.take = function(who, spec)
    holder, keys = who, spec
    assert(#spec.both == 8)
    return true
end
local extras
wc.capture.extra = function(who, list)
    assert(who == "spells")
    extras = {}
    for _, key in ipairs(list) do extras[key] = true end
    return true
end
local slots = {
    [23] = { kind = "spell", id = 332, n = "Spell 2", h = {id = 777, n = "Hold"} },
    [28] = { kind = "spell", id = 332, n = "Spell 2", h = {id = 778, n = "Double", dt = 1} },
}
local function write(page, set, pos, slot)
    if failed then return false, "failed" end
    assert(page == 1)
    writes[#writes+1] = { set, pos, slot }
    local v = slots[set*10+pos] or {}
    v.kind, v.id, v.n = "spell", 330 + slot, "Spell " .. slot
    slots[set*10+pos] = v
    return true
end
wc.padMap = {
    dpadState = function() return {want = true,d = {["1"] = "Map"}} end,
    slotAt = function(_, set, pos) return slots[set*10+pos] or {kind = "none", s = set*10+pos} end,
    putSpell = write, putCombat = write,
    putHold = function(pg, set, pos, kind, id, tab, form)
        assert(kind == "spell" and tab == "normal" and form == 987)
        writes[#writes+1] = { set, pos, id, "hold" }
        return true
    end,
    forms = function() return {{id=987, n="Cat"}} end,
    formFight = function(form, pos, set)
        assert(form == 987)
        if set == 4 and pos == 5 then return { id = 404, n = "Pounce" } end
    end,
    putCombatForm = function(form, pos, id, set)
        assert(form == 987)
        return write(1, set, pos, id)
    end,
}
local function touch(op, n)
    local id = guard()
    ops.spells("vb" .. op)
    ops.spells("vb" .. ((op+n)%13))
    assert(last.armadaAck == id)
end
local function press(key)
    keys.press(key, true)
    keys.press(key, false)
end
start(331)
assert(extras.PADBACK and extras.PADLSTICK and extras.PADRSTICK)
keys.press("PADRSHOULDER")
assert(last.bf and last.wings.fight)
keys.press("PADLSHOULDER")
assert(not last.bf and not last.wings.fight)
assert(last.wings.sets[1][1].locked and last.wings.sets[1][1].press.n == "Map")
press("PADDLEFT")
assert(#writes == 0 and not last.wings.review)
buttons[1] = true
keys.press("PAD1", true)
buttons[1] = false
keys.press("PAD1", false)
assert(last.wings.review.set == 2 and last.wings.review.pos == 8 and last.wings.sets[2][8].alt.dt == 1)
keys.press("PAD1", false)
assert(#writes == 0)
press("PAD2")
assert(not last.wings.review and last.mode == "bind" and #writes == 0)
buttons[1] = true
press("PADDRIGHT")
assert(last.wings.review.set == 2 and last.wings.review.pos == 3 and #writes == 0)
buttons[1] = false
press("PAD1")
assert(last.mode == "book" and last.sel == 331 and last.bound.pad.b == 2 and last.bound.pad.p == 3)
assert(extras.PADBACK and not extras.PADLSTICK and not extras.PADRSTICK)
assert(#writes == 1 and writes[1][3] == 1 and slots[23].h.id == 777)
keys.press("PAD1", false)
assert(#writes == 1 and last.mode == "book")
print("A fresh press confirmed the pinned chord after trigger release. B and repeated releases wrote nothing. Hold survived.")

press("PAD1")
touch(1, 8)
assert(last.wings.review.pos == 8 and #writes == 1)
touch(8, 1)
assert(not last.wings.review and #writes == 1)
touch(1, 8)
slots[28].id = 444
touch(8, 2)
assert(last.mode == "bind" and last.wings.sets[2][8].press.id == 444 and #writes == 1)
touch(1, 8)
combat = true
press("PAD1")
combat = false
assert(#writes == 1)
failed = true
touch(8, 2)
assert(last.mode == "bind" and not last.wings.review and #writes == 1)
failed = false
touch(1, 8)
touch(8, 2)
assert(last.mode == "book" and #writes == 2 and writes[2][1] == 2 and writes[2][2] == 8)
assert(slots[28].h.id == 778)
print("Touch replacement rechecked the assignment, refused combat and a failed commit, then retried once.")

press("PADBACK")
buttons[2] = true
press("PAD2")
assert(#writes == 3 and writes[3][1] == 3 and writes[3][2] == 7 and last.mode == "book")
buttons[2] = false
press("PAD1")
press("PAD2")
assert(#writes == 3 and last.mode == "book")
press("PAD1")
touch(1, 3)
assert(last.note == "bind-same" and not last.wings.review and #writes == 3)
touch(9, 2)
buttons[1] = true
keys.press("PADDRIGHT",true)
now = now + 1
keys.press("PADDRIGHT",false)
assert(last.wings.review.alt and #writes == 3)
press("PAD1")
assert(writes[4][4] == "hold" and last.bound.pad.hold)
buttons[1] = false
press("PAD1")
guard()
ops.spells("bf-on")
touch(9, 2)
touch(3, 5)
assert(last.wings.review and last.wings.form == 987 and #writes == 4)
touch(8, 2)
assert(#writes == 5 and last.bound.pad.form == 987 and last.bound.pad.fight and writes[5][1] == 4)
print("Empty B chord, bare cancel, alternate replacement and both-trigger combat form reached their own targets.")

-- The packaged PadMap reads the real spell and hold stores. Only the game
-- APIs for a character, the action slots and the pickup cursor are supplied.
wc.charKey = function() return "Mage-Test", "Mage", "Test" end
wc.charKeyInfo = function() return {} end
C_GamepadUI = { GetFirstGamepadActionStorageSlotIndex = function() return 181 end }
Constants = { GamepadActionBarConstants = {
    NUM_SLOTS_PER_GAMEPAD_ACTION_BAR = 8,
    NUM_PAGEABLE_SLOTS_PER_GAMEPAD_ACTION_BAR_PAGE_UNIT_STANDARD_PAGE = 32,
    NUM_RESERVED_SLOTS_PER_GAMEPAD_ACTION_BAR_PAGE_UNIT = 4,
} }
local map, cursor, puts = {}, nil, 0
C_Spell = { GetSpellName = function(id) return "Spell " .. (id - 330) end,
            GetSpellSubtext = function(id) return "Rank " .. (id - 330) end }
C_SpellBook.PickupSpellBookItem = function(slot) cursor = slot + 330 end
ClearCursor = function() cursor = nil end
GetActionInfo = function(s) if map[s] then return "spell", map[s] end end
PlaceAction = function(s) map[s], puts = cursor, puts + 1 end
dofile("armada/assets/addons/WowCompanionSpells/PadMap.lua")
local s = wc.spellsStorageFor(1, 2, 3)
map[s] = 332
assert(wc.padMap.putHold(1,2,3,"spell",2,"normal",0))
start(331)
assert(encode(last.wings.sets[2][9]):find('"locked":false', 1, true))
touch(1,3)
assert(puts == 0 and last.wings.review.rank == "Rank 2" and last.wings.sets[2][3].alt.id == 332)
touch(8,2)
assert(last.mode == "book" and last.bound.pad.p == 3 and puts == 1)
local after = wc.padMap.slotAt(1,2,3,0)
assert(after.id == 331 and after.h.id == 332)
print("The packaged PadMap replaced only the reviewed action slot and kept its alternate.")

-- A previous choice cannot be applied to a spell that moved out of its book slot.
start(332)
touch(1,3)
assert(last.wings.review and puts == 1)
C_SpellBook.GetSpellBookItemInfo = function() return { itemType = 1, spellID = 999 } end
touch(8,2)
assert(puts == 1 and last.mode == "bind" and not last.wings.review)
touch(8,1)
assert(last.mode == "book" and puts == 1)
print("A changed spellbook rank invalidated the pending review. Back returned without writing.")
