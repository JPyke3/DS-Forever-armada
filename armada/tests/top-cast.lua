-- Exercise Hub's actual layout store and cast bar commands without a game client.
local function noop() end
local now, combat, character, applied = 10, false, "One-Realm", 0
GetTime = function() return now end
InCombatLockdown = function() return combat end
C_Timer = { After = noop, NewTicker = noop }
SlashCmdList = {}
CreateFrame = function() return setmetatable({}, {__index=function() return noop end}) end
local root = "armada/assets/addons/"
dofile(root .. "WowCompanion/Safety.lua")
local wc = WowCompanion
wc.emit = noop
wc.charKey = function() return character end
wc.encode, wc.send, wc.push = function(d) return d end, noop, noop
dofile(root .. "WowCompanion/TapPad.lua")
dofile(root .. "WowCompanionHub/Hub.lua")
local lay = wc.layEditor
lay.pieces.cbar = {
    base=function() return 960, 850 end, size=function() return 200, 40 end,
    off=function() return -100,-20 end, apply=function() applied=applied+1 end,
    want=function() return true end, on=function() return false end, sn=100, sx=100,
}
lay.order, lay.ready = {"cbar"}, true
local function move(...)
    for _,col in ipairs({...}) do wc.hub.castLayoutTap(col); now=now+0.15 end
end
move(41,46,55,46,53,44)
assert(not wc.lay.saved("cbar"))
move(53)
local e = assert(wc.lay.saved("cbar"))
assert(e.dx==0 and e.dy==-580 and e.s==100 and applied==1)
character="Two-Realm"
assert(not wc.lay.saved("cbar"))
move(41,42,51,42,51,42,51)
e=assert(wc.lay.saved("cbar"))
assert(e.dx==-860 and e.dy==-830)
combat=true
move(40)
assert(wc.lay.saved("cbar"))
combat=false
move(40)
assert(not wc.lay.saved("cbar"))
character="One-Realm"
assert(wc.lay.saved("cbar").dy==-580 and applied==3)
print("top cast position, bounds, combat, character isolation and reset passed")
