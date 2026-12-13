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
local options = {
    ["ui.shown"]=true, ["ui.locked"]=false, ["ui.opacity"]=1, ["ui.compact"]=false, ["ui.style"]="standard",
    ["nav.arrow"]=true, ["nav.routeLines"]=true, ["behavior.autoAccept"]=false, ["behavior.autoTurnin"]=false,
    ["qol.sellJunk"]=false, ["qol.buyGoals"]=false, ["qol.autoRepair"]=false,
}
local paused, shown, pinned, skipped, ticked, opened, service, panel = false, 2, false, {}, false
local P, E = Polestar, Polestar.Engine
P.Get = function(key) return options[key] end
P.Set = function(key, v) assert(options[key] ~= nil); options[key] = v end
P.Paused = function() if paused then return "hand" end end
P.TogglePaused = function() paused = not paused end
P.UI = {
    ShowLookup=function() panel = "lookup" end,
    ShowOptions=function() panel = "options" end,
    GuideCarried=value("carried"), ShowQuestRoom=function() panel = "cleanup" end,
}
P.Handins, P.RoutePlan = {Ready=value({101})}, {Unneeded=value({102})}
P.Free = {IsOn=value(false),Toggle=function() end}
local trip, manual, failure, nextStop
local services = {
    {key="innkeeper",label="Innkeeper"},
    {key="vendor",label=fixture and "Vendor" or "Marchand",page={{key="vendor",label=fixture and "Nearest" or "Proche"},{key="reagents",label="Reagents"}}},
    {key="flight",label="Flight master"},
    {key="repair",label="Repair"},
    {key="trainer",line=171,label="Alchemy trainer"},
    {key="trainer",line=164,label="Blacksmithing trainer"},
    {key="bank",label="Banker"},
    {key="mailbox",label="Mailbox"},
    {key="stable",label="Stable master"},
    {key="auction",label="Auctioneer"},
}
local vendor = {map=47,x=0.34,y=0.54,title="Vendor Rissa"}
local keeper = {map=47,x=0.41,y=0.53,title="Keeper Dawn"}
P.Nav.nearby = {
    MenuItems=value(services),
    Find=function() return nil, failure end,
    Go=function(key, line)
        if failure then return false end
        service, manual = line or key, nil
        trip = {name=vendor.title,label=key=="vendor" and services[2].label or "Innkeeper",target=vendor}
        return true
    end,
}
P.Nav.Trip = function() return trip end
P.Nav.IsOverride = function() return trip ~= nil or manual ~= nil end
P.Nav.EndTrip = function() trip=nil; return true end
P.Nav.GetRouteGeometry = function()
    local stop = nextStop or (trip and trip.target)
    if not stop then return geometry end
    return {legs={{kind="walk",pts={{0,400,750},{0,412,735},{0,1000-stop.y*1000,1000-stop.x*1000}}}}}
end
P.Nav.API.Target = function()
    local t = trip and trip.target or manual or (guide and keeper)
    if t then return {map=t.map,x=t.x,y=t.y,title=t.title,next=nextStop} end
end
P.Compat = {IsOnQuest=value(true), IsQuestReadyForTurnIn=value(false), GetQuestTitle=C_QuestLog.GetTitleForQuestID}
P.CharState = value({skipped={woods=skipped}})
E.GetStepIndex = function() return shown end
E.Next = function() shown = math.min(shown+1, 3) end
E.Prev = function() shown = math.max(shown-1, 1) end
E.Goto = function(i) shown = i end
E.OpenTab = function(id) opened = id; return 2 end
E.ClosedTabs = value({{guideId="lost",title="Closed guide"}})
E.ReopenClosedTab = E.OpenTab
E.IsPinned = function() return pinned end
E.PinQuest = function(q, on) assert(q == 101); pinned = on; return true end
E.Skip = function() local i = shown; skipped[i] = true; E.Next(); return i end
E.Unskip = function(i) skipped[i] = nil; shown = i; return true end
E.ToggleGoal = function(i, g) assert(i == 2 and g == 3); ticked = not ticked; return true end
E.GetStepView = function(i)
    return {title=names[99+i], current=3, note="The keeper waits by the bridge.",
        goals={{text="Find the keeper", index=1, tickable=true, status="done"},
               {text="Talk to Keeper Dawn", index=3, quest=101, tickable=true, ticked=ticked,
                status=ticked and "done" or "active", npcName="Keeper Dawn", t="talk"}}}
end
local layers = {
    ["nav.target"]={{map=47,x=41,y=53,f="e"}},
    ["nav.areas"]={{c=0,wx=497,wy=635,areaOnly=true,hull={471,620,499,648,514,640,513,607}}},
    ["nav.spots"]={{map=47,x=36,y=49},{map=47,x=38,y=53}},
    ["nav.goals"]={{map=47,x=34,y=52}}, ["nav.route"]={{c=0,wx=415,wy=630,step=1}},
    ["quests.turnin"]={{map=47,x=31,y=62}}, ["quests.available"]={{map=47,x=30,y=49}},
    ["maps.services"]={{c=0,wx=401,wy=618}}, ["nav.upcoming"]={{map=47,x=44,y=43,text="3"}},
}
P.Compat.MapToWorld = function(m,x,y,f)
    if x==41 and y==53 and f then assert(f=="e") end
    if m==47 then return 0,1000-y*10,1000-x*10 end
end
P.Pins = {GetLayer=function(name) return layers[name] end, IsLayerVisible=value(true)}
local function waypoint() return guide and {map=47,x=41,y=53,stepIndex=shown,goalIndex=2,label="Keeper Dawn",kind="talk"} end
E.GetWaypoint = waypoint
local replayStage = stage == "nearby" or stage == "vendor" or stage == "transfer"
    or stage == "arrived" or stage == "guide-free" or stage == "disabled"
local emit = stage == "guide" or replayStage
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
    actionbar={hudS={player={hp=1150,hpMax=1260,mp=460,mpMax=720,powerType=0}}},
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
local function frame(op, stamp, ...)
    local cells, sum = {38,12,op,math.floor(stamp / 36),stamp % 36,...}, 0
    for i = 3,#cells do sum = sum + cells[i] end
    cells[#cells + 1] = sum % 36
    last.pgop = nil
    tap(cells)
    assert(last.pgop and last.pgop.op == op)
    return last.pgop.ok, last.pgop.why
end
local function tool(key, serviceKey, line)
    for i, row in ipairs(last.pguide.tools) do
        if row.k == key and (not serviceKey or (row.key == serviceKey and row.line == line)) then
            return function(arg) return frame(26, row.s, math.floor(i / 36), i % 36, arg or 0) end
        end
    end
    error("missing control: " .. key)
end
local function checkMenu()
    WC.charKey = value("Proofrunner-Realm")
    assert(last.pguide.comp and options["ui.shown"])
    assert(frame(30, 468, 1) and last.pguide.attached)
    local stamp = last.pguide.gs
    assert(last.pgstep.cur == 3 and last.pgstep.g[2].who == "Keeper Dawn")
    assert(frame(22, stamp, 0, 3) and last.pgstep.i == 3 and shown == 2)
    assert(not frame(23, stamp, 0, 2, 1) and not ticked)
    assert(frame(23, stamp, 0, 2, 3) and last.pgstep.g[2].ti)
    assert(frame(23, stamp, 0, 2, 3) and not last.pgstep.g[2].ti)
    assert(frame(24, stamp) and shown == 3)
    assert(not frame(28, stamp, 0, 2) and not skipped[2])
    assert(frame(25, stamp) and shown == 2)
    assert(frame(28, stamp, 0, 2) and skipped[2] and last.pguide.u == 1)
    assert(frame(29, stamp) and not skipped[2] and shown == 2)
    assert(frame(15, stamp, 0, 1) and shown == 1)
    assert(frame(16, stamp) and shown == 2)
    local accept = tool("accept")
    InCombatLockdown = value(true)
    assert(not accept() and last.pgop.why == "combat" and not options["behavior.autoAccept"])
    assert(not frame(27, last.pglist.ls, 0, 2) and not opened)
    InCombatLockdown = value(false)
    WC.pqol.choose(0)
    assert(accept() and options["behavior.autoAccept"])
    WC.pqol.apply()
    assert(options["behavior.autoAccept"] and not options["behavior.autoTurnin"])
    assert(not accept() and last.pgop.why == "changed" and options["behavior.autoAccept"])
    assert(tool("vendor")() and options["qol.sellJunk"] and options["qol.buyGoals"])
    assert(tool("repair")() and options["qol.autoRepair"])
    assert(not tool("opacity")(5) and options["ui.opacity"] == 1)
    assert(tool("opacity")(13) and options["ui.opacity"] == 0.65)
    assert(tool("shown")() and not options["ui.shown"] and not paused)
    assert(frame(24, stamp) and shown == 3 and not options["ui.shown"])
    assert(tool("shown")() and options["ui.shown"])
    assert(tool("pause")() and paused)
    assert(tool("pause")() and not paused)
    assert(tool("service")() and service == "innkeeper")
    assert(tool("pin")() and pinned)
    assert(tool("pin")() and not pinned)
    assert(tool("lookup")() and panel == "lookup")
    assert(tool("options")() and panel == "options")
    assert(not tool("free")() and last.pgop.why == "refused")
    assert(frame(27, last.pglist.ls, 0, 2) and opened == "vale")
    assert(tool("reopen")() and opened == "lost")
    P.UI.ShowLookup = nil
    assert(not tool("lookup")() and last.pgop.why == "changed")
    assert(frame(14, 468))
    WC.snapshot("heartbeat")
    assert(not WC.pg.isOpen())
    assert(frame(13, 468) and last.pguide.tb)
    now = now + 30
    assert(frame(13, 469))
    now = now + 35
    assert(WC.pg.isOpen())
    assert(frame(30, 468, 1))
    assert(tool("shown")() and not options["ui.shown"])
    tap({36,0,1,11,14,27,19,2})
    assert(WC.pnav.active)
    InCombatLockdown = value(true)
    assert(frame(30, 468, 0) and not WC.pg.attached() and not WC.pg.isOpen())
    assert(not options["ui.shown"] and not last.pguide.comp)
    assert(not frame(24, stamp) and shown == 3)
    WC.snapshot("login")
    assert(not WC.pg.isOpen() and not last.pguide.comp)
    InCombatLockdown = value(false)
    tick()
    assert(not WC.pnav.active and not trip and options["ui.shown"] and options["behavior.autoAccept"])
    assert(not paused and shown == 3)
    options["ui.shown"] = false -- independently hidden
    assert(frame(30, 468, 1) and frame(30, 468, 0))
    assert(not options["ui.shown"])
    options["ui.shown"] = true
    assert(frame(30, 468, 1) and frame(13, 468))
    assert(tool("service")())
    local independent = {}
    trip = independent -- the player replaced this trip
    assert(tool("shown")() and not options["ui.shown"])
    now = now + 61
    tick()
    assert(not WC.pg.attached() and options["ui.shown"] and trip == independent)
    trip = nil
    assert(frame(30, 468, 1) and frame(13, 468))
end
if not fixture then checkMenu() end
if replayStage then
    E.PendingRouteChoice = value(nil)
    WC.pg.dirty(false)
end
Polestar.Nav.API.Active = function() return true, nil end
assert(frame(30, 468, 1))
tick()
assert(last.pgpins.m==47 and last.pgpins.gs==last.pguide.gs and last.pgpins.i==shown)
assert(last.pgpins.pins[1].x==470 and last.pgpins.pins[1].y==590 and #last.pgpins.pins[2].h==8)
assert(last.pgactive.legs[1].p[5]==415 and #last.pgpins.pins==10)
assert(last.pgactive.dest.m==47 and last.pgactive.dest.x==0.41 and last.pgactive.dest.t=="Keeper Dawn")

local function checkManualRoute(vendorTool)
    local api, oldNavigate, oldActive = P.Nav.API, P.Nav.API.Navigate, P.Nav.API.Active
    api.Navigate = function(_, map, x, y)
        manual = {map=map,x=x,y=y,title="Manual quest"}
        trip = nil
        return true
    end
    api.Active = function() return true, manual and "DSForever" end
    tap({36,0,1,11,14,27,19,2})
    local previous = manual
    assert(vendorTool() and last.pgactive.back and not manual)
    assert(tool("endTrip")() and manual and manual.x == previous.x and last.pgactive.none)
    assert(vendorTool() and last.pgactive.back)
    tap({36,0,1,11,11,27,19,2})
    previous = manual
    tick()
    assert(last.pgactive.none and manual == previous)
    tap({39})
    manual = nil
    api.Navigate, api.Active = oldNavigate, oldActive
end

local function checkNearby()
    assert(frame(13, 468))
    local vendorTool = tool("service", "vendor")
    for _, serviceRow in ipairs(last.pguide.tools) do
        if serviceRow.key == "vendor" then assert(serviceRow.t == (fixture and "Vendor" or "Marchand")) end
    end
    if fixture and stage == "nearby" then return end
    if not fixture then
        tap({38,8})
        tick()
        assert(WC.pg.displayTarget.t == "Keeper Dawn")
        nextStop = {map=47,x=0.30,y=0.57,title="Guide transfer"}
        tick()
        assert(WC.pg.displayTarget.t == nextStop.title)
        tap({38,9})
        nextStop = nil
        tick()
        assert(not WC.pg.displayTarget)
        failure = "missing"
        local ok, why = vendorTool()
        assert(not ok and why == "nearby missing" and not trip and last.pgactive.dest.t == "Keeper Dawn")
        failure = nil
        services[1], services[2] = services[2], services[1]
        assert(not vendorTool() and last.pgop.why == "changed" and not trip)
        vendorTool = tool("service", "vendor")
        InCombatLockdown = value(true)
        assert(not vendorTool() and last.pgop.why == "combat" and not trip)
        InCombatLockdown = value(false)
        assert(tool("service", "trainer", 171)() and service == 171)
        assert(tool("endTrip")())
    end
    if stage == "guide-free" then
        guide = nil
        WC.pg.dirty(true)
        tick()
        assert(last.pguide.none and last.pgactive.none)
        vendorTool = tool("service", "vendor")
    end
    local shownBefore = shown
    assert(vendorTool() and shown == shownBefore and service == "vendor")
    assert(last.pgactive.trip and last.pgactive.dest.t == "Vendor Rissa" and not last.pgactive.next)
    if not fixture then
        local saved = trip
        P.Nav.GetTarget = value(saved.target)
        P.Nav.IsOverride = value(true)
        P.Nav.StartTrip = function(target, name, label, ends)
            trip = {target=target,name=name,label=label,ends=ends}
            return trip
        end
        UnitIsGhost = value(true)
        trip = nil
        tick()
        assert(last.pgactive.none and not WC.pg.displayTarget and not trip)
        UnitIsGhost = value(false)
        tick()
        assert(last.pgactive.dest.t == "Vendor Rissa" and trip ~= saved and trip.target == saved.target)
        assert(WC.pg.displayTarget.t == "Vendor Rissa")
        P.Nav.GetTarget, P.Nav.StartTrip = nil, nil
        P.Nav.IsOverride = function() return trip ~= nil or manual ~= nil end
    end
    if fixture and (stage == "vendor" or stage == "guide-free") then return end
    nextStop = {map=47,x=0.30,y=0.57,title="Raven Hill flight master",kind="walk"}
    tick()
    assert(WC.pg.displayTarget.t == nextStop.title)
    assert(last.pgactive.next.t == nextStop.title and last.pgactive.dest.t == "Vendor Rissa")
    if fixture and stage == "transfer" then return end
    nextStop = nil
    if stage == "disabled" then
        assert(frame(30, 468, 0) and last.pgactive.none and not trip and not last.pguide.comp)
        return
    end
    local oldEnd = tool("endTrip")
    P.Nav.EndTrip(true)
    tick()
    assert(last.pgactive.dest.t == "Keeper Dawn")
    if fixture then return end
    assert(vendorTool())
    assert(not oldEnd() and last.pgop.why == "changed" and trip)
    assert(tool("endTrip")() and not trip and last.pgactive.dest.t == "Keeper Dawn")

    checkManualRoute(vendorTool)

    E.GetWaypoint = value(nil)
    tick()
    assert(last.pgactive.none and last.pgpins.pins[1].k == "target")
    E.GetWaypoint = waypoint
    assert(frame(30, 468, 0))
    assert(not vendorTool() and last.pgop.why == "disabled")
    tap({38,7})
    tap({38,10})
    assert(shown == shownBefore and options["behavior.autoAccept"])
    assert(frame(30, 468, 1) and frame(13, 468))
end
if not fixture or replayStage then checkNearby() end
if fixture and replayStage then return end
if not fixture then
    P.Pins.IsLayerVisible = function(name) return name ~= "nav.spots" end
    tick()
    assert(#last.pgpins.pins == 8)
    P.Pins.IsLayerVisible = value(true)
    for i=1,1000 do layers["nav.spots"][i]={map=47,x=33,y=53} end
    tick()
    assert(#last.pgpins.pins==38 and #WC.encode(last.pgpins)<32768)
    assert(frame(30,468,0) and last.pgpins.none)
    assert(frame(30,468,1) and frame(13,468))
end
Polestar.Nav.API.Active = function() return true, "DSForever" end
emit = false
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
