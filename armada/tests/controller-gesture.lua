local function noop() end
local now, holder, column, combat, active = 10, "pad:armada", -1, false, 1
local ops, docs, changes, timers = {}, {}, {}, {}
C_Timer = { After = function(delay, run) timers[delay] = run end }
GetTime = function() return now end
InCombatLockdown = function() return combat end
CreateFrame = function() return { SetScript = noop, RegisterEvent = noop } end
C_SpellBook = { GetNumSpellBookSkillLines = function() return 0 end }
dofile("armada/assets/addons/WowCompanion/Safety.lua")
local wc = WowCompanion
local encode = wc.encode
wc.encode, wc.send, wc.push = function(doc) return doc end, function(doc) docs[doc.type] = doc end, noop
wc.pad = {
    slotFor = function() column = column + 1; return column end,
    op = function(row, _, handler) ops[row] = handler end,
}
wc.capture = {
    version = 1, state = function() return { holder = holder } end,
    take = function(who, spec) assert(not holder and spec.noFight); holder = who; return true end,
    release = function(who) assert(holder == who); holder = nil end,
}
local leased = true
wc.armadaPad = {
    close = function() assert(holder == "pad:armada"); holder = nil end,
    leased = function() return leased end,
}
local function record(...)
    changes[#changes + 1] = table.concat({...}, ":")
    return true
end
wc.partyOk = true
wc.padMap = {
    page = function() return 1 end, emit = noop,
    slotAt = function(_, _, pos) return { kind = pos == 5 and "spell" or "none" } end,
    putSpell = record, move = record, putHold = record,
    holdOk = function() return true end, holdOn = function() return true end,
    holdAt = function() return { id = 331 } end, holdModeStep = noop, holdMode = record, alertSet = record,
    party = { cfg = function() return { spells = {{id = 332}} } end, put = record },
}
dofile("armada/assets/addons/WowCompanionSpells/Book.lua")
dofile("armada/assets/addons/WowCompanionSpells/PadTabCtl.lua")
local spells = { { id = 331, slot = 15 }, { id = 332, slot = 16 } }
wc.spellsBindableList = function() return spells end
wc.spellsActiveSet = function() return active end
local function control() return docs.spellsctl.ctl end
local function cursor() return docs.padtabctl.c end
local function guard()
    ops.spells("suggest")
    assert(control().armadaRev == cursor().armadaRev)
    return assert(control().guard)
end
local function edit(op, n, during, refused)
    local ticket = guard()
    ops.spells("vb" .. op)
    if during then during() end
    ops.spells("vb" .. ((op + n) % 13))
    assert(control().armadaAck == ticket)
    assert((control().note == "armada-refused") == (refused or false), op .. "/" .. n)
end
local press = wc._spellsBook.press
ops.spells("croom")
assert(control().armadaCapture and holder == "spells" and cursor().focus == "tabs")
press("PADDRIGHT")
assert(cursor().view == "combat")
edit(0, 1)
edit(1, 2)
edit(2, 8)
assert(cursor().focus == "skills" and #changes == 0)
edit(3, 1)
assert(cursor().chooser.entries[1].id == 331)
edit(9, 1, function() spells[1], spells[2] = spells[2], spells[1] end, true)
assert(#changes == 0)
edit(9, 1)
assert(changes[1] == "1:2:8:16")
edit(2, 5)
edit(3, 3)
assert(cursor().carry.pos == 5 and #changes == 1)
edit(2, 4)
assert(changes[2] == "1:2:5:1:2:4:normal")
print("The cursor captured Right, selected before binding, rejected a changed spell, and moved only the selected layer.")
edit(0, 2)
edit(2, 6)
edit(4, 2)
assert(cursor().sheet == 2)
edit(5, 4, function() press("PADDDOWN") end, true)
edit(5, 4, function() now = now + 3 end, true)
edit(5, 4, function() combat = true end, true)
combat = false
edit(5, 4, function() holder = "bags" end, true)
holder = "spells"
edit(5, 4, function() active = 3 end, true)
active = 1
wc.padTabCtl.sync()
assert(#changes == 2)
edit(2, 6)
edit(4, 2)
edit(5, 4)
edit(6, 1)
edit(8, 8)
assert(changes[3] == "1:2:6:combat:4" and changes[4] == "1:2:6:combat:13")
assert(changes[5] == "1:2:6:2:19")
press("PAD2")
assert(cursor().focus == "modes" and not cursor().sheet)
edit(0, 3)
edit(1, 1)
edit(2, 7)
edit(3, 1)
edit(9, 2)
assert(changes[6] == "b:332")
print("Timing and alerts reached the selected side. Expired, moved, busy and combat edits were refused. Party B bound.")
edit(0, 1)
edit(2, 8)
edit(3, 1)
wc.padMap.putSpell = function() return false, "refused" end
edit(9, 1, nil, true)
assert(cursor().note == "put" and cursor().placementRefused and #changes == 6)
print("A declined game placement produced a refusal receipt.")
edit(2, 8)
edit(3, 2)
assert(cursor().chooser.hold)
edit(9, 1)
assert(changes[7] == "1:2:8:spell:16:normal")
edit(2, 5)
edit(3, 1)
edit(9, 1)
assert(cursor().box.kind == "replace" and #changes == 7)
edit(3, 5, function() spells[1].slot = 19 end, true)
assert(cursor().note == "changed" and #changes == 7)
print("Alternate selection kept its tab. A changed spell could not replace the confirmed button.")
local ticket = guard()
ops.spells("vo0")
assert(not holder and not cursor().on and control().armadaAck == ticket)
ops.spells("croom")
press("PAD2")
assert(not holder and control().note == "left-B")
ops.spells("croom")
leased = false
timers[7]()
assert(not holder and not cursor().on)
print("Close, physical Back and a lost companion lease released the capture.")

-- Exercise the packaged bar store and receipts, including its real document deduplication.
SlashCmdList = {}
wc.charKey = function() return "Proof" end
C_Spell = { GetSpellName = function(id) if id ~= 777 then return "Spell " .. id end end }
dofile("armada/assets/addons/WowCompanion/ActionBar.lua")
local cb = wc.castBar
cb.ready, leased = true, true
wc.encode = function(doc) return doc.type == "castbar" and encode(doc) or doc end
wc.send = function(doc)
    if type(doc) == "string" then docs.castbar = doc else docs[doc.type] = doc end
end
spells = {{id=331,slot=1}, {id=332,slot=2}, {id=333,slot=3,gen=true}, {id=334,slot=4,prof=true}}
wc.padMap.extraList = function() return {{kind="mount",id=5,n="Brown Horse"}} end
assert(cb.put(1, "spell", 331))
local bar = docs.castbar
assert(bar:find("Spell 331", 1, true))
ops.spells("croom")
edit(12, 1, nil, true)
edit(12, 5)
assert(docs.castbar == bar and cursor().view == "castbar" and cursor().pos == 5 and cursor().chooser.row == 1)
press("PADDRIGHT")
assert(cursor().chooser.row == 2 and cursor().pos == 5)
spells[2].slot = 12
press("PAD1")
assert(cursor().note == "changed" and not cb.at(5))
press("PAD1")
assert(cb.at(5).id == 332 and docs.castbarack.ok and docs.castbarack.op == "put" and docs.castbarack.s == 5)
assert(docs.castbar ~= bar and not cursor().chooser)
print("Home opened slot 5 in the game chooser. D-pad Right and A placed the displayed spell there.")
edit(11, 6)
edit(10, 2)
local entries = cursor().chooser.entries
assert(entries[1].key == "gen" and entries[2].id == 333 and entries[3].key == "prof" and entries[4].id == 334)
assert(entries[5].key == "mount" and entries[6].n == "Brown Horse")
edit(9, 3)
assert(cursor().chooser.entries[3].folded and cursor().chooser.entries[4].key == "mount")
press("PAD1")
assert(cursor().chooser.entries[4].id == 334)
press("PADDDOWN")
assert(cursor().chooser.row == 4)
edit(9, 4)
assert(cb.at(6).id == 334)
edit(11, 7)
edit(10, 2)
edit(9, 6, nil, true)
assert(not cb.at(7) and not docs.castbarack.ok and cursor().placementRefused)
print("General, Professions and Mounts shared a folding chooser. A refused mount was not applied.")
edit(11, 1)
edit(3, 3)
press("PADDRIGHT")
press("PAD1")
assert(cb.at(2).id == 331 and not cb.at(1))
press("PAD3")
edit(11, 5)
assert(cb.at(2).id == 332 and cb.at(5).id == 331 and docs.castbarack.op == "swap")
edit(11, 5)
edit(9, 3)
assert(cursor().box.kind == "clear")
edit(3, 5, function() cb.put(5,"spell",335) end, true)
assert(cb.at(5).id == 335)
edit(11, 5)
edit(9, 3)
edit(3, 5)
assert(not cb.at(5) and docs.castbarack.op == "clear")
print("Touch and pad shared move, swap and clear. A stale confirmation kept the replacement skill.")
edit(0, 2)
edit(11, 1, nil, true)
WowCompanionSpellsDB.castBarShow = true
edit(11, 1)
edit(9, 1)
assert(cb.at(1,"f").id == 331 and not cb.at(1))
edit(0, 3)
edit(11, 2)
edit(9, 2)
assert(cb.at(2,"p").id == 332 and cb.at(2).id == 332)
edit(2, 8)
assert(cursor().view == "party" and cursor().focus == "pright")
guard()
ops.spells("vo0")
assert(not holder)
local function drop(src, dest, during, refused)
    ops.spells("suggest")
    local key = control().guard
    ops.spells("vb" .. (src - 1))
    if during then during() end
    ops.spells("vb" .. ((src - 1 + dest) % 13))
    assert(control().armadaAck == key and (control().note == "armada-refused") == (refused or false))
end
drop(2, 8, function() combat = true end, true)
combat = false
assert(not cb.at(8) and #cb.queue == 0)
drop(2, 8, function() cb.put(8,"spell",336) end, true)
assert(cb.at(8).id == 336 and cb.at(2).id == 332)
drop(2, 8)
assert(cb.at(8).id == 332 and cb.at(2).id == 336)
drop(8, 9)
assert(not cb.at(8) and cb.at(2,"p").id == 332 and cb.at(1,"f").id == 331)
print("Home drops swap and remove only base slots. A fight or changed bar refused the entire gesture.")
