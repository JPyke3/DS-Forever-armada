local function noop() end
local body, writes, copies, combat, refuse = "/startattack\n/wave", 0, 0, false, false
local tap, field, ack, state, holder
GetTime = function() return 10 end
C_Timer = { After = function(t, f) if t == 0 then f() end end }
CreateFrame = function() return { RegisterEvent = noop, SetScript = noop } end
InCombatLockdown = function() return combat end
GetNumMacros = function() return 1, 0 end
GetMacroInfo = function(i) if i == 1 then return "Bolt", 134400, body end end
EditMacro = function(i, name, icon, text)
    assert(not combat and i == 1 and name == nil and icon == nil)
    writes = writes + 1
    if not refuse then body = text end
    return i
end
IsSecureCmd = function(cmd) return cmd == "/startattack" or cmd == "/stopattack" or cmd == "/use" end
dofile("armada/assets/addons/WowCompanion/Safety.lua")
local wc = WowCompanion
wc.encode, wc.push = function(doc) return doc end, noop
wc.send = function(doc)
    if doc.type == "macack" then ack = doc end
    if doc.type == "macros" then state = doc.m end
end
wc.pad = {
    rows = {},
    describe = function() return { rows = { mac = 46 } } end,
    secureRow = function(name, cols, _, handler)
        assert(name == "mac" and cols == 38)
        wc.pad.rows.mac, tap = {}, handler
        return 46
    end,
}
wc.capture = {
    version = 4, state = function() return { holder = holder } end,
    take = function(who) holder = who; return true end, release = function() holder = nil end,
}
wc.chatField = {
    open = function(k) field = k end, name = function() return field and field.name end,
    close = function() field = nil end,
}
wc.padMap = { macroEdited = function(name)
    assert(name == "Bolt" and not combat)
    copies = copies + 1
    return { r = 2, f = 1, s = 1, t = 1 }
end }
dofile("armada/assets/addons/WowCompanionSpells/Spells.lua")
assert(wc.macroRoom.ensure())
local function pick(slot) tap(state.keys.s0 + slot); tap(state.keys.a) end
local function command(key)
    pick(state.b.ch.cmd)
    for i, row in ipairs(state.b.pop.rows) do
        if row.k == key then pick(i - 1); return end
    end
    error("missing action " .. key)
end
tap(state.keys.h)
pick(0)
pick(2)
command("stopattack")
assert(state.ws.l == 1 and writes == 0)
combat = true
tap(state.keys.b)
assert(ack.op == "keep" and state.ws.why == "combat" and writes == 0)
combat = false
pick(2)
tap(state.keys.b)
assert(ack.ok and ack.op == "back" and ack.w.r == 2 and state.sv and body == "/stopattack\n/wave")
assert(writes == 1 and copies == 1)
pick(3)
local first = state.kid
body = "/stopattack\n/cheer"
assert(not field.done("/dance") and ack.why == "changed" and not state.sv and writes == 1)
tap(state.keys.kx)
pick(3)
assert(state.kid ~= first)
refuse = true
assert(not field.done("/dance") and ack.why == "refused" and not ack.w and copies == 1)
refuse = false
assert(field.done("/dance") and body == "/stopattack\n/dance" and copies == 2)
pick(2)
command("startattack")
body = "/stopattack\n/wave"
tap(state.keys.ok)
assert(not ack.ok and ack.why == "changed" and state.ws and not state.sv and writes == 3)
tap(state.keys.b)
pick(21)
for i, row in ipairs(state.b.pop.rows) do if row.k == "tip" then pick(i - 1); break end end
assert(state.b.pop.forc == "tip")
tap(state.keys.b)
assert(state.b.t == "#showtooltip" and writes == 3)
tap(state.keys.ok)
assert(body == "#showtooltip\n/stopattack\n/wave" and writes == 4 and copies == 3)
tap(state.keys.y)
assert(state.pop.k == "more" and not state.mv)
tap(state.keys.b)
tap(state.keys.x)
assert(state.rem == 1 and writes == 4)
tap(state.keys.b)
assert(not state.rem and writes == 4)
local function stale(op)
    body = body .. "\n/wave"
    tap(state.keys.a)
    assert(ack.op == op and not ack.ok and ack.why == "changed" and writes == 4 and copies == 3)
end
tap(state.keys.x)
stale("remove")
tap(state.keys.s0 + 3)
tap(state.keys.y)
tap(state.keys.s0 + 4)
assert(state.mv.from == 2 and state.mv.at == 3)
stale("move")
local function more(op)
    pick(22)
    for i, row in ipairs(state.pop.rows) do
        if row.o == op then pick(i - 1); return end
    end
    error("missing option " .. op)
end
more("del")
assert(state.del)
stale("delete")
more("pre")
pick(0)
tap(state.keys.ok)
assert(state.ps.arm)
stale("preset")
print("Macros kept combat drafts, saved on B, checked stale and refused writes, and pinned Tooltip above movable lines.")
