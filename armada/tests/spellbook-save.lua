local function noop() end
local root = "armada/assets/addons/"
local now, combat, holder, character = 1, false, nil, "Mage-Test"
local events, spellIds = {}, { 331, 332 }
local map, cursor, puts = {}, nil, 0
GetTime = function() return now end
InCombatLockdown = function() return combat end
SlashCmdList = {}
hooksecurefunc = noop
CreateFrame = function()
    local f = { events = {} }
    function f:RegisterEvent(name) self.events[name] = true end
    function f:SetScript(name, fn)
        if name == "OnEvent" then events[#events + 1] = { self, fn } end
    end
    return setmetatable(f, { __index = function() return noop end })
end
C_Timer = { After = noop, NewTicker = noop }
C_SpellBook = {
    GetNumSpellBookSkillLines = function() return 1 end,
    GetSpellBookSkillLineInfo = function() return { itemIndexOffset = 0, numSpellBookItems = 2 } end,
    GetSpellBookItemInfo = function(i)
        return { itemType = 1, spellID = spellIds[i], actionID = spellIds[i], name = "Spell " .. i }
    end,
    PickupSpellBookItem = function(slot) cursor = spellIds[slot] end,
}
C_Spell = {
    GetSpellName = function(id) return "Spell " .. id end,
    GetSpellTexture = function() return 1 end,
}
C_GamepadUI = { GetFirstGamepadActionStorageSlotIndex = function() return 181 end }
Constants = { GamepadActionBarConstants = {
    NUM_SLOTS_PER_GAMEPAD_ACTION_BAR = 8,
    NUM_PAGEABLE_SLOTS_PER_GAMEPAD_ACTION_BAR_PAGE_UNIT_STANDARD_PAGE = 32,
    NUM_RESERVED_SLOTS_PER_GAMEPAD_ACTION_BAR_PAGE_UNIT = 4,
} }
ClearCursor = function() cursor = nil end
GetActionInfo = function(s) if map[s] then return "spell", map[s] end end
PlaceAction = function(s) map[s], puts = cursor, puts + 1 end
WowCompanionSpellsDB = { castBarShow = true }

dofile(root .. "WowCompanion/Safety.lua")
local wc = WowCompanion
local receipts, rider, sent, controlReports = {}, nil, nil, 0
wc.charKey = function() return character end
wc.charKeyInfo = function() return {} end
wc.snapshot = noop
wc.onSnapshot = function(kind, fn) if kind == "spells" then rider = fn end end
local encode = wc.encode
local observed = {}
wc.encode = function(doc)
    local line = encode(doc)
    if doc.type == "spellsaveack" then observed[line] = doc end
    return line
end
wc.send = function(line)
    if observed[line] then
        receipts[#receipts + 1] = observed[line]
    elseif line:find('"type":"spellsctl"', 1, true) then
        controlReports = controlReports + 1
    elseif line:find('"type":"spells"', 1, true) then
        sent = line
    end
end
wc.push, wc.emit = noop, noop
wc.capture = {
    version = 1, state = function() return { holder = holder } end,
    take = function(who) holder = who; return true end, release = function() holder = nil end,
}
dofile(root .. "WowCompanion/TapPad.lua")
dofile(root .. "WowCompanion/ActionBar.lua")
dofile(root .. "WowCompanionSpells/Spells.lua")
dofile(root .. "WowCompanionSpells/Book.lua")
dofile(root .. "WowCompanionSpells/PadMap.lua")

local row = wc.pad.rows.spells
assert(row.row == 3 and row.n == 60 and row.onPress)
local idleCell = { SetAttribute = function(_, _, value) assert(value == nil) end }
for col = 40, 59 do row.init(idleCell, col) end
local press = row.onClick
local function binding()
    rider("manual")
    local book = wc.collectSpells()
    local b = assert(wc.spellsBinding(book, false))
    assert(sent:find('"binding":', 1, true) and sent:find('"rev":' .. b.rev, 1, true))
    assert(b.normal[1].form == 0 and b.combat[1].fight == true)
    return b, book.items[1].pv, book.pet and book.pet.items[1].pv
end
local function frame(rev, nonce, number, target)
    local data = string.format("%07x%06x%02x%03x", rev, nonce, number, target)
    local sum = 0
    for i = 1, #data do sum = (sum * 257 + data:byte(i)) % 65521 end
    data = data .. string.format("%04x", sum)
    local taps, last = {57}, 0
    for i = 1, #data do
        last = (last + tonumber(data:sub(i, i), 16) + 1) % 17
        taps[#taps + 1] = 40 + last
    end
    taps[#taps + 1] = 58
    return taps
end
local function tap(sequence, first, last)
    for i = first or 1, last or #sequence do press(sequence[i]) end
end
local function receipt(rev, nonce, ok, why)
    local ack = receipts[#receipts]
    assert(ack and ack.rev == rev and ack.nonce == nonce and ack.ok == ok and ack.why == why)
end
local function fire(name)
    for _, entry in ipairs(events) do
        if entry[1].events[name] then entry[2](entry[1], name) end
    end
end

fire("PLAYER_ENTERING_WORLD")
wc.castBar.send(true)
local b, number = binding()
local spellSlot = wc.spellsStorageFor(1, 2, 3)
local controller = frame(b.rev, 17, number, 24)
tap(controller, 1, 23)
assert(puts == 0 and #receipts == 0)
now = now + 6
press(58)
assert(puts == 0 and #receipts == 0)
tap(controller, 1, 12)
tap(controller, 14)
assert(puts == 0 and #receipts == 0)
local corrupt = frame(b.rev, 17, number, 24)
corrupt[5] = 40 + (corrupt[5] - 39) % 17
tap(corrupt)
assert(puts == 0 and #receipts == 0)

holder = "pad:armada"
tap(controller)
receipt(b.rev, 17, true)
assert(map[spellSlot] == 331 and puts == 1 and #receipts == 1 and controlReports == 0)
tap(controller)
receipt(b.rev, 17, false, "stale")
assert(puts == 1 and #receipts == 2)
print("A complete Save assigned one spell without taking capture or using spellsctl. Partial, corrupt, expired, and replayed saves wrote nothing.")

b, number = binding()
assert(b.normal[1].sets[2][3].press.id == 331)
map[spellSlot] = 332
tap(frame(b.rev, 18, number, 24))
receipt(b.rev, 18, false, "slot")
assert(puts == 1 and map[spellSlot] == 332)

b, number = binding()
spellIds[1] = 888
tap(frame(b.rev, 19, number, 24))
receipt(b.rev, 19, false, "spell")
assert(puts == 1)
spellIds[1] = 331

holder = "bags"
tap(frame(b.rev, 20, number, 24))
receipt(b.rev, 20, false, "busy")
holder = nil
combat = true
tap(frame(b.rev, 21, number, 24))
receipt(b.rev, 21, false, "combat")
combat = false
assert(puts == 1)

tap(frame(b.rev, 22, number, 25))
receipt(b.rev, 22, true)
assert(wc.padMap.slotAt(1, 2, 3, 0).h.id == 331 and puts == 1)
print("Save rechecked the live slot, spellbook rank, capture, and combat state. An alternate Save preserved the press.")

b, number = binding()
assert(b.barRev == wc.castBar.armadaRev and b.cboff == false)
tap(frame(b.rev, 23, number, 1775))
receipt(b.rev, 23, true)
assert(wc.castBar.at(8, "f").id == 331 and not wc.castBar.at(8))

b, number = binding()
tap(frame(b.rev, 29, number, 1775))
receipt(b.rev, 29, true)
assert(not wc.castBar.at(8, "f"), "Saving the same spell must remove the reviewed tap-to-cast assignment")

b, number = binding()
assert(wc.castBar.put(8, "spell", 332))
tap(frame(b.rev, 24, number, 1767))
receipt(b.rev, 24, false, "bar")
assert(wc.castBar.at(8).id == 332)

GetNumShapeshiftForms = function() return 1 end
GetShapeshiftFormInfo = function() return 1, true, true, 123 end
b, number = binding()
assert(b.active == 1 and b.forms[1].id == 123 and b.combat[2].form == 123)
tap(frame(b.rev, 26, number, 308))
receipt(b.rev, 26, true)
assert(wc.padMap.formFight(123, 5, 4).id == 331 and puts == 1)

local pet = true
local playerItem = C_SpellBook.GetSpellBookItemInfo
C_SpellBook.HasPetSpells = function() if pet then return 1, "Pet" end end
PetHasSpellbook = function() return pet end
C_SpellBook.GetSpellBookItemInfo = function(slot, bank)
    if bank ~= 1 then return playerItem(slot) end
    if pet and slot == 1 then return { itemType = 3, spellID = 500, actionID = 500, name = "Pet spell" } end
end
local petNumber
b, number, petNumber = binding()
pet = false
tap(frame(b.rev, 27, petNumber, 1760))
receipt(b.rev, 27, false, "spell")
assert(not wc.castBar.at(1))
pet = true
tap(frame(b.rev, 28, petNumber, 1760))
receipt(b.rev, 28, true)
assert(wc.castBar.at(1).id == 500)

b, number = binding()
local loading = frame(b.rev, 25, number, 1767)
tap(loading, 1, 12)
fire("PLAYER_LEAVING_WORLD")
tap(loading, 13)
assert(receipts[#receipts].nonce == 28 and wc.castBar.at(8).id == 332)
print("The real add-ons saved combat form, pet, and cast bar assignments and rejected a changed cast bar and a request interrupted by loading.")
