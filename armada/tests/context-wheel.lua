-- Run from the repository root. The game, controller and TapPad are simulated.
local addon = "armada/assets/addons/"
local now, combat, holder, capture, stick = 100, false
local docs, ops, cells, tickers = {}, {}, {}, {}
local function noop() end
local function value(v) return function() return v end end
GetTime = function() return now end
InCombatLockdown = function() return combat end
IsLoggedIn = value(true)
GetCurrentKeyBoardFocus = noop
SlashCmdList = {}
C_Timer = { After = noop, NewTicker = function(delay, fn)
    if delay == 0.1 then tickers[#tickers + 1] = fn end
end }
local function tick()
    now = now + 0.1
    for _, fn in ipairs(tickers) do fn() end
end
function CreateFrame(_, name)
    local frame = {
        RegisterEvent = noop, RegisterForClicks = noop, HookScript = noop,
        SetScript = function(_, event, fn) if event == "OnGamePadStick" then stick = fn end end,
        EnableGamePadStick = noop, IsGamePadStickEnabled = value(true),
        Show = noop, Hide = noop, IsShown = value(false),
    }
    if name then _G[name] = frame end
    return frame
end
dofile(addon .. "WowCompanion/Safety.lua")
dofile(addon .. "WowCompanion/Sink.lua")
local wc = WowCompanion
wc.encode, wc.send, wc.push = function(doc) return doc end, function(doc) docs[doc.type] = doc end, noop
wc.capture = {
    version = 25, state = function() return { holder = holder } end,
    take = function(id, spec)
        assert((not holder or holder == id) and spec.noFight)
        holder, capture = id, spec
        return true
    end,
    release = function(id) assert(id == holder); holder = nil end,
}
wc.padMap = { armadaWorld = function() return not combat end }
wc.pad = {
    onLayout = noop,
    op = function(row, _, handler) ops[row] = handler; return 1 end,
    secureRow = function(row, n, init)
        if row ~= "pfocus" then return 1 end
        for col = 0, n - 1 do
            local btn = {
                SetAttribute = function(self, k, v) self[k] = v end,
                GetAttribute = function(self, k) return self[k] end,
                HookScript = function(self, k, fn) self[k] = fn end,
            }
            init(btn, col)
            cells[col] = btn
        end
        return 13
    end,
}
dofile(addon .. "WowCompanionHub/Hub.lua")
dofile(addon .. "WowCompanionSpells/Radial.lua")
dofile(addon .. "WowCompanionQuests/Quests.lua")
local guid = { player = "self", target = "mage", party2 = "mage" }
UnitGUID = function(u) return guid[u] end
UnitName = function(u) return u == "player" and "Proofrunner" or "Trailkeeper", "Hills" end
UnitIsUnit = function(a, b) return guid[a] == guid[b] end
UnitInParty = value(true)
local enabled = true
UnitPopupUninviteButtonMixin = { GetText = value("Uninvite"), IsEnabled = function() return enabled end }
UnitPopupPromoteButtonMixin = { GetText = value("Promote to Party Leader") }
UnitPopupInspectButtonMixin = { GetText = value("Inspect") }
UnitPopupFollowButtonMixin = { GetText = value("Follow") }
UnitPopupSetFocusButtonMixin = { GetText = value("Set Focus") }
UnitPopupMenus = {
    PARTY = { GetEntries = value({ UnitPopupUninviteButtonMixin, UnitPopupPromoteButtonMixin,
        UnitPopupInspectButtonMixin, UnitPopupFollowButtonMixin, UnitPopupSetFocusButtonMixin }) },
    SELF = { GetEntries = value({ UnitPopupSetFocusButtonMixin }) },
}
local function click(col)
    local btn = assert(cells[col])
    btn:PreClick("LeftButton", true)
    local action = btn.type and (btn.macrotext or btn.type)
    btn:PostClick("LeftButton", true)
    btn:PreClick("LeftButton", false)
    btn:PostClick("LeftButton", false)
    assert(btn.type == nil)
    return action
end
local pad = wc.armadaPad
pad.renew()
assert(pad.leased())
wc.pmenu.read("target", "radial")
local menu = docs.pmenu
assert(menu.boot == 1000 and menu.armada and menu.unit == "party2" and menu.src == "radial")
assert(menu.items[1].sc == 31 and menu.items[1].cf and menu.items[2].sc == 32 and menu.items[2].cf)
assert(holder == "pad:armada" and pad.sticks())
assert(stick(nil, "Movement", 1, 0) and stick(nil, "Left", 1, 0))
capture.press("PAD4", false)
assert(not docs.armadapad)
assert(not stick(nil, "Right", 0, 1))
assert(docs.armadapad.event == "aim" and docs.armadapad.sector == 0)
assert(stick(nil, "Left", -1, 0) and docs.armadapad.sector == 0)
capture.press("PADDRIGHT", true)
assert(docs.armadapad.event == "press" and docs.armadapad.key == "PADDRIGHT")
assert(click(31) == "/uninvite Trailkeeper-Hills")
assert(click(32) == "/promote party2")
enabled = false
assert(not click(31))
local followed
FollowUnit = function(unit) followed = unit end
ops.qact(nil, 33); ops.qact(nil, 33)
assert(followed == "party2")
followed = nil
local promote = cells[32]
promote:PreClick("LeftButton", true)
assert(promote.type == "macro")
promote:PostClick("LeftButton", true)
guid.target = "rogue"
promote:PreClick("LeftButton", false)
assert(not promote.type and not promote.macrotext)
promote:PostClick("LeftButton", false)
assert(not click(32) and not click(2))
ops.qact(nil, 33); ops.qact(nil, 33)
assert(not followed)
tick()
assert(not holder and docs.armadapad.event == "released")
wc.pmenu.read("party2", "radial", true)
assert(not holder and not docs.pmenu.armada and docs.pmenu.again == 1)
ops.qact(nil, 34)
assert(docs.pmenu.unit == "player" and holder and not stick(nil, "Left", 1, 0))
assert(docs.armadapad.sector == 2 and click(0) == "focus")
pad.close()
pad.startEdge(true)
assert(docs.armadapad.event == "acquired" and not stick(nil, "Left", 0, -1))
assert(docs.armadapad.sector == 4)
capture.press("PADDRIGHT", true); capture.press("PADDRIGHT", false)
assert(docs.armadapad.event == "dpad")
pad.startEdge(false)
pad.room()
assert(holder == "pad:armada" and #capture.pass == 0)
local extra = {}
for _, key in ipairs(capture.extra) do extra[key] = true end
for _, key in ipairs({ "PADBACK", "PADLTRIGGER", "PADRTRIGGER", "PADLSHOULDER", "PADRSHOULDER" }) do
    assert(extra[key])
end
for _, key in ipairs({ "PAD3", "PAD4", "PADBACK", "PADLTRIGGER", "PADRTRIGGER" }) do
    capture.press(key)
    assert(docs.armadapad.event == "press" and docs.armadapad.key == key)
end
pad.startEdge(true); pad.startEdge(false)
assert(docs.armadapad.key == "PADFORWARD" and holder == "pad:armada")
pad.wheel()
capture.press("PADDLEFT", true); capture.press("PADDLEFT", false)
assert(docs.armadapad.event == "dpad")
wc.padMap.single = value(true)
pad.room()
assert(#capture.pass == 1 and capture.pass[1] == "PAD3")
pad.close()
pad.browse()
assert(not holder)
wc.padMap.single = nil
pad.browse()
assert(holder == "pad:armada" and docs.armadapad.event == "browse")
capture.press("PADRSHOULDER")
assert(docs.armadapad.key == "PADRSHOULDER")
pad.close()
pad.homeBags(false)
assert(holder == "pad:armada" and docs.armadapad.event == "homebags")
pad.homeBags(true)
wc.pmenu.read("party2", "party")
assert(not docs.pmenu.armada and not pad.menuCurrent())
assert(not stick(nil, "Right", 0, -1) and docs.armadapad.event == "tipdown")
pad.close()
assert(not holder and docs.armadapad.event == "released")
holder = "spells"
wc.pmenu.read("party2", "party")
assert(holder == "spells" and not docs.pmenu.armada)
holder = nil
wc.pmenu.read("party2", "party")
assert(holder and docs.pmenu.armada and docs.pmenu.items[5].scr == "party")
local before = docs.armadapad
capture.press("PAD1", true)
pad.interrupt()
capture.press("PAD1", false)
assert(docs.armadapad == before)
capture.press("PAD1", true)
capture.press("PAD1", false)
assert(docs.armadapad.event == "press" and docs.armadapad.key == "PAD1")
pad.homeBags(true)
assert(pad.menuCurrent())
assert(not stick(nil, "Right", 0, 1) and docs.armadapad.event == "aim")
now = now + 20
pad.renew()
assert(not click(31))
tick()
assert(not holder)
ops.qact(nil, 26)
wc.pmenu.read("party2", "party")
assert(holder)
local run = wc.pmenu.run
wc.pmenu.run = function() error("a pair crossed menu generations") end
ops.qact(nil, 26)
wc.pmenu.run = run
combat = true
assert(not click(31))
tick()
assert(docs.armadapad.event == "released")
print("Target movement, menu actions, stale and disabled picks, and Pause, Home Bags and Book capture passed.")
