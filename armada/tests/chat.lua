local function noop() end
local ops, last, posts, held, grouped = {}, nil, {}, true, true
local now, capture_changed, on_event = 1, nil, nil
local raided, guilded = false, false
local channel_number, channel_name = 5, "Trade - City"
SlashCmdList = {}
GetTime = function() return now end
IsInGroup = function() return grouped end
IsInRaid = function() return raided end
IsInGuild = function() return guilded end
GetChannelList = function() return channel_number, channel_name, false end
GetChannelName = function(n) return n == channel_number and n or 0 end
InCombatLockdown = function() return false end
CreateFrame = function()
    return { RegisterEvent = noop, SetScript = function(_, name, fn)
        if name == "OnEvent" then on_event = fn end
    end }
end
C_Timer = { After = noop, NewTicker = noop }
C_ChatInfo = {
    SendChatMessage = function(body, channel, _, target)
        posts[#posts + 1] = { body, channel, target }
    end,
}

dofile("armada/assets/addons/WowCompanion/Safety.lua")
local wc = WowCompanion
wc.encode = function(doc) return doc end
wc.send = function(doc) last = doc end
wc.push = noop
wc.capture = {
    state = function() return { holder = held and "pad:chat" or "npc" } end,
    onChange = function(callback) capture_changed = callback; return true end,
}
wc.pad = {
    op = function(name, _, handler) ops[name] = handler end,
    secureRow = function(name, width, _, after)
        ops[name] = function(col)
            assert(col < width, "cell unavailable")
            after(col)
        end
    end,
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
local function armadaBody()
    grouped = true
    begin(17)
    ops.chr(nil, 24)
    ops.chs(nil, 17)
    ops.chcmd(4)
    assert(last.row == "chcmd" and last.op == "body" and last.ok and last.len == 2)
end

armadaBody()
ops.chcmd(5)
assert(last.op == "send" and not last.ok and #posts == 2)
ops.chcmd(6)
assert(not last.ok and #posts == 2)

armadaBody()
ops.chq(nil, 16)
ops.chcmd(6)
assert(not last.ok and #posts == 2)

armadaBody()
grouped = false
ops.chcmd(6)
assert(not last.ok and #posts == 2)

armadaBody()
held = false
capture_changed()
held = true
capture_changed()
ops.chcmd(6)
assert(not last.ok and #posts == 2)

armadaBody()
local fieldWrites = 0
assert(wc.chatField.open({
    text = "borrowed",
    holds = function() return true end,
    done = function() fieldWrites = fieldWrites + 1; return true end,
}))
ops.chcmd(6)
assert(not last.ok and #posts == 2 and fieldWrites == 0)
wc.chatField.close()
ops.chcmd(6)
assert(not last.ok and #posts == 2)

armadaBody()
now = now + 3
ops.chcmd(6)
assert(not last.ok and #posts == 2)

armadaBody()
ops.chcmd(6)
assert(last.row == "chcmd" and last.col == 6 and last.ok and last.len == 0)
assert(#posts == 3 and posts[3][1] == "Hi" and posts[3][2] == "PARTY")
ops.chcmd(6)
assert(not last.ok and #posts == 3)

local function check(column, target)
    begin(column)
    if target then
        ops.chq(nil, 14)
        ops.chq(nil, 13)
        for _, key in ipairs(target) do ops[key[1]](nil, key[2]) end
        ops.chq(nil, 15)
    end
    ops.chr(nil, 24)
    ops.chs(nil, 17)
    ops.chq(nil, 25)
    ops.chcmd(4)
end

local whisper = { {"chr", 18}, {"chs", 23} }  -- Bo
local trade = { {"chr", 5} }
local function refuse(column)
    local before = #posts
    ops.chcmd(column)
    assert(last.op == "send" and not last.ok and #posts == before)
end

check(22, whisper)
assert(last.checked.body == "Hi!" and last.checked.target == "Bo")
ops.chq(nil, 14)
ops.chq(nil, 13)
ops.chr(nil, 19)
ops.chr(nil, 32)   -- CP, same length and hash as Bo
ops.chq(nil, 15)
assert(last.tlen == 2 and last.th == 2157)
refuse(10)
check(22, whisper)
now = now + 3
refuse(10)
check(22, whisper)
ops.chcmd(10)
assert(last.ok and #posts == 4 and posts[4][1] == "Hi!" and posts[4][2] == "WHISPER" and posts[4][3] == "Bo")

check(11, trade)
assert(last.checked.channelName == "Trade - City" and last.checked.target == "5")
channel_number = 3
refuse(11)
channel_number = 5
check(11, trade)
channel_name = "Trade - Other City"
refuse(11)
channel_name = "Trade - City"
check(11, trade)
ops.chcmd(11)
assert(last.ok and #posts == 5 and posts[5][1] == "Hi!" and posts[5][2] == "CHANNEL" and posts[5][3] == 5)

check(17)
on_event(nil, "GROUP_ROSTER_UPDATE")
refuse(6)
raided = true
check(18)
raided = false
refuse(7)
guilded = true
check(19)
guilded = false
refuse(8)
guilded = true
check(19)
ops.chcmd(8)
assert(last.ok and #posts == 6 and posts[6][1] == "Hi!" and posts[6][2] == "GUILD" and posts[6][3] == nil)
check(20)
ops.chcmd(9)
assert(last.ok and #posts == 7 and posts[7][1] == "Hi!" and posts[7][2] == "YELL" and posts[7][3] == nil)
print("Chat add-on guarded and legacy synthetic sends passed")
