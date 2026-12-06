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
