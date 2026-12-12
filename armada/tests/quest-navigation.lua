-- Run from the repository root. --fixture prints the real add-ons' WCB1 records.
local addon = "armada/assets/addons/"
local now, pending, tickers, last = 100, {}, {}, {}
local fixture, stage = arg[1] == "--fixture", arg[2] or "guide"
local function value(v) return function() return v end end
GetTime = function() return now end
GetServerTime = value(100000)
UnitLevel = value(22)
UnitRace = function() return "Human", "Human", 1 end
UnitClass = function() return "Priest", "PRIEST", 5 end
UnitFactionGroup = value("Alliance")
UnitIsGhost = value(false)
InCombatLockdown = value(false)
debugprofilestop = value(0)
SlashCmdList = {}
C_Timer = {
    After = function(_, run) pending[#pending + 1] = run end,
    NewTicker = function(delay, run) if delay == 1 then tickers[#tickers + 1] = run end end,
}
CreateFrame = function() return { RegisterEvent = function() end, SetScript = function() end } end
local function drain()
    for _ = 1, 100 do
        if #pending == 0 then return end
        local queue = pending
        pending = {}
        for _, run in ipairs(queue) do run() end
    end
    error("snapshot did not finish")
end
local function tick()
    now = now + 1
    for _, run in ipairs(tickers) do run() end
    drain()
end
local names = { [100] = "Find the messenger", [101] = "Deliver the letter", [102] = "Light the beacon", [103] = "The next watch" }
C_QuestLog = {
    GetAllCompletedQuestIDs = value({100}),
    GetTitleForQuestID = function(q) return names[q] end,
    GetNumQuestLogEntries = value(2),
    GetInfo = function(i) return { questID = 100+i, title = names[100+i], level = 22 } end,
    GetLogIndexForQuestID = function(id) if id == 101 or id == 102 then return id-100 end end,
    IsQuestFlaggedCompleted = function(id) return id == 100 end,
}
C_Map = { GetAreaInfo = value("Duskwood"), GetBestMapForUnit = value(47), GetMapInfo = value({name="Duskwood"}),
          GetMapWorldSize = function() return 1000, 1000 end }
LibQuestieDB = {
    RequireContract = value(true), Enum = {raceMaskById = {[1]=1}},
    Support = { Get = value({private={areaIdToUiMapId={[10]=47}}}) },
    QuestDB = {
        GetAllIds = value({100,101,102,103}), zoneOrSort = value(10), name = C_QuestLog.GetTitleForQuestID,
        questLevel = value(22), requiredLevel = value(20), specialFlags = value(0), questFlags = value(0),
        preQuestSingle = function(q) if q == 101 or q == 103 then return {100} end end,
        startedBy = function(q) if q == 103 then return {{42}} end end,
    },
    NpcDB = { GetAllIds = value({42}), name = value("Keeper Dawn"), spawns = value({[10]={{35,45}}}) },
    ObjectDB = { GetAllIds = value({}), IdsByName = value({}) },
    EraToForever = function(_, x, y) return x, y end,
}
local guides = { {id="woods", title="The Night Watch", zone=47, minLevel=20, maxLevel=24},
                 {id="vale", title="The Green Vale", zone=48, minLevel=24, maxLevel=28} }
local guide = guides[1]
local geometry = {legs={{kind="walk",pts={{0,400,750},{0,455,710},{0,415,630},{0,470,590}}}}}
Polestar = {
    Guides = { List=value(guides), Get=value(guide) },
    Engine = {
        GetGuide=function() return guide end, GetStepIndex=value(2), GetLiveStep=value(2), GetStepCount=value(3),
        GetProgress=function() return 1,3 end,
        GetTabs=function() return {{guideId="woods",title=guides[1].title},{guideId="vale",title=guides[2].title}},1 end,
        GetStepView=function(i) return {title=names[99+i], goals={{text="Talk to Keeper Dawn",index=1}}} end,
        PendingRouteChoice=value("woods"),
        GetRouteChoice=value({from="woods",fromTitle="Duskwood",options={{id="vale",title="The forest road",recommended=true}}}),
    },
    Nav = { API = { Navigate=value(true), Active=function() return true, "DSForever" end, Follow=value(true), Unfollow=value(true) },
            GetRouteGeometry=function() return geometry end, IsHeld=function() return UnitIsGhost() end },
    QoL = {},
}
local emit = stage == "guide"
C_Log = { LogMessage=function(line) if fixture and emit then print("[N][Lua] " .. line) end end }
dofile(addon .. "WowCompanion/Safety.lua")
dofile(addon .. "WowCompanion/Sink.lua")
local WC = WowCompanion
WC.push = function() end
WC.snapshot = function(reason) WC.runRiders(reason) end
local encode, send = WC.encode, WC.send
local byWire = {}
WC.encode = function(doc)
    local wire = encode(doc)
    if type(doc) == "table" and doc.type then byWire[wire] = doc end
    return wire
end
WC.send = function(wire)
    local doc = byWire[wire]
    if doc then last[doc.type] = doc end
    return send(wire)
end
local pnav
WC.pad = { op = function(row, _, handler) if row == "pnav" then pnav = handler end end }
dofile(addon .. "WowCompanion/Map.lua")
WC.pad = nil
dofile(addon .. "WowCompanionQuests/Quests.lua")
WC.send(WC.encode({type="hello"}))
WC.send(WC.encode({type="full",player={name="Proofrunner",level=22,class="Priest"},
    map={mapID=47, zone="Duskwood", subzone="Raven Hill", x=0.25, y=0.60, rect={c=0,t=1000,b=0,l=1000,r=0},
         quests={{questID=101,x=0.41,y=0.53},{questID=102,x=0.15,y=0.63}}}}))
WC.snapshot("login")
drain()
assert(last.qie and last.qie.n == 1 and last.qie.c == 1, WC.questiePins.state())
assert(last.qie.z[1][2] == 1 and last.qie.z[1][3] == 4)
assert(last.qiedone.q[1][3] == 10 and last.qiedone.q[1][4] == 22)
assert(last.qiechain.c[1][1][4] == 2 and last.qiechain.c[1][2][4] == 1)
assert(last.qdbavail.q[1].gn == "Keeper Dawn")
assert(last.pguide.ta == 1 and last.pglist.g[2].t == "The Green Vale")
assert(last.pgstep.i == 2 and last.pgsteps.t[2] == names[101])
assert(last.pgroute.fs == last.pguide.fs and last.pgroute.o[1].rec)
local function tap(columns)
    for _, col in ipairs(columns) do pnav(nil, col) end
end
local selected
Polestar.Engine.SelectTab = function(index) selected = index end
tap({38,12,18,24,29,2,1})
assert(selected == 2 and last.pgop.ok)
tap({36,0,1,11,14,27,19,2})
assert(last.pnav.ok and WC.pnav.m == 47)
tick()
assert(last.pnavroute.legs[1].p[5] == 415)
tap({37})
assert(WC.pnav.keepAt == now)
emit = stage == "ghost"
UnitIsGhost = value(true)
Polestar.QoL.GetDeathAdvice = value({choice="corpse",corpseWX=470,corpseWY=590,corpseC=0,corpseYards=175,via=true})
tick()
assert(last.pdeath.via == 1 and last.pnavroute.death)
emit = stage == "withdraw" or stage == "no-guide"
geometry = nil
tick()
assert(last.pnavroute.none)
UnitIsGhost = value(false)
Polestar.QoL.GetDeathAdvice = value(nil)
guide = nil
WC.pg.dirty(true)
tick()
assert(last.pdeath.none and last.pgroute.none and last.pguide.none)
tap({39})
assert(last.pnav.op == "cancel" and not WC.pnav.active)
emit = stage == "withdraw"
Polestar = nil
tick()
assert(last.pguide.have == false)
if not fixture then print("Quest navigation fixture passed") end
