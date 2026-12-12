local function noop() end
local ops, last, posts, held, grouped = {}, nil, {}, true, true
SlashCmdList = {}
GetTime = function() return 1 end
IsInGroup = function() return grouped end
InCombatLockdown = function() return false end
CreateFrame = function() return { RegisterEvent = noop, SetScript = noop } end
C_Timer = { After = noop, NewTicker = noop }
C_ChatInfo = {
    SendChatMessage = function(body, channel)
        posts[#posts + 1] = { body, channel }
    end,
}

dofile("armada/assets/addons/WowCompanion/Safety.lua")
local wc = WowCompanion
wc.encode = function(doc) return doc end
wc.send = function(doc) last = doc end
wc.push = noop
wc.capture = { state = function() return { holder = held and "pad:chat" or "npc" } end }
wc.pad = {
    op = function(name, _, handler) ops[name] = handler end,
    secureRow = function(name, _, _, after) ops[name] = after end,
}
dofile("armada/assets/addons/WowCompanion/Chat.lua")

local function begin(column)
    ops.chq(nil, column)
    ops.chq(nil, 15)
    ops.chq(nil, 13)
    assert(last.type == "chatt" and last.op == "clear" and last.ok and last.len == 0)
end

begin(17)
ops.chr(nil, 24)
ops.chs(nil, 17)
ops.chq(nil, 25)
ops.chq(nil, 15)
assert(#posts == 0 and last.op == "body" and last.len == 3 and last.h == 72480 and last.ty == "PARTY")
ops.chq(nil, 23)
assert(#posts == 1 and posts[1][1] == "Hi!" and posts[1][2] == "PARTY")
assert(last.op == "send" and last.ok and last.len == 0 and last.h == 0)

begin(17)
ops.chcmd(3)
ops.chq(nil, 27)
ops.chcmd(2)
ops.chr(nil, 25)
ops.chq(nil, 15)
assert(last.len == 2 and last.h == 6214)
grouped = false
ops.chq(nil, 23)
assert(not last.ok and last.len == 2 and #posts == 1)
ops.chq(nil, 16)
held = false
ops.chq(nil, 23)
assert(not last.ok and #posts == 1)
held = true
ops.chq(nil, 23)
assert(last.ok and #posts == 2 and posts[2][1] == "é" and posts[2][2] == "SAY")
print("Chat add-on synthetic sends passed")
