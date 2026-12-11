local addon = "armada/assets/addons/"
local fixture = arg[1] == "--fixture"
local now, frames, timers = 100, {}, {}
local docs = {}
local instance, level, inLog, completed = "Moonstone Vault", 22, false, false

GetTime = function() return now end
GetServerTime = function() return 100000 end
UnitLevel = function() return level end
GetInstanceInfo = function() return instance or "Outdoors", instance and "party" or "none" end
InCombatLockdown = function() return false end
SlashCmdList = {}
C_Timer = { After = function(delay, run) timers[#timers + 1] = { now + delay, run } end }
C_Log = { LogMessage = function(line) if fixture then print("[N][Lua] " .. line) end end }
C_QuestLog = {
    GetNumQuestLogEntries = function() return 0 end,
    GetLogIndexForQuestID = function(id) return id == 101 and inLog and 1 or 0 end,
    IsQuestFlaggedCompleted = function(id) return id == 101 and completed end,
}
C_Item = {
    GetItemInfoInstant = function(id) return nil, nil, nil, nil, id == 7001 and 8101 or nil end,
    GetItemIconByID = function(id) return id == 7002 and 8102 or nil end,
}
GetFileIDFromPath = function(path)
    if path == "Interface\\Icons\\INV_Box_01" then return 8103 end
end
CreateFrame = function()
    local frame = { events = {}, scripts = {} }
    function frame:RegisterEvent(event) self.events[event] = true end
    function frame:SetScript(script, run) self.scripts[script] = run end
    frames[#frames + 1] = frame
    return frame
end

local function event(event)
    for _, frame in ipairs(frames) do
        if frame.events[event] then frame.scripts.OnEvent(frame, event) end
    end
end

local function step(dt)
    now = now + dt
    local scheduled = timers
    timers = {}
    for _, timer in ipairs(scheduled) do
        if now >= timer[1] then timer[2]() else timers[#timers + 1] = timer end
    end
end

local function drain()
    for _ = 1, 100 do
        if #timers == 0 then return end
        step(0.25)
    end
    error("a journal fixture timer did not finish")
end

local function label(name, x)
    return { GetText = function() return name end, GetLeft = function() return x end }
end

local journalAddon = {
    BAKED_PORTRAITS = { [61] = 2 },
    STATIC_DISPLAY_IDS = { [441] = 55 },
    BakedPortraitPath = function(_, id) return "Interface\\AddOns\\ForeverDungeonJournal\\Media\\" .. id end,
    BOSS_LEVELS = { ["Moonstone Vault"] = { ["Vault Keeper"] = 24 } },
    DB = {
        ["Tideglass Burrow"] = { level = "13-17" },
        ["Moonstone Vault"] = {
            level = "19-25", location = "The Lantern Coast", icon = 8100,
            bosses = {
                { name = "Vault Keeper", npcID = 441, loot = { { 7001, "Moonstone Band", "Finger", 3 } } },
                { name = "Sealed Chest", lootChest = true },
                { name = "Absent Sentry", customIcon = "Interface\\AddOns\\ForeverDungeonJournal\\Media\\missing.tga" },
            },
            quests = {
                { id = 101, name = "Light the Vault", level = 22, faction = "Neutral",
                  objective = "Recover the lantern and return to the coast.",
                  rewards = "500 XP", rewardItems = { { 7002, "Keeper's Torch", 2 } },
                  startMap = { mapID = 47, x = 0.28, y = 0.53, label = "Lantern Quay" } },
            },
        },
        ["Ashwood Cellar"] = { level = "20-25" },
    },
}
ForeverDungeonJournal_NS = journalAddon
ForeverDungeonJournalDB = { displayIDs = { [441] = 61 } }
ForeverDungeonJournalFrame = {
    mapTab = label("Map", 1), questsTab = label("Quests", 2), bossesTab = label("Bosses", 3),
}

dofile(addon .. "WowCompanion/Safety.lua")
dofile(addon .. "WowCompanion/Sink.lua")
local WC = WowCompanion
local encode, send = WC.encode, WC.send
WC.push = function() end
WC.snapshot = function(reason) WC.runRiders(reason) end
WC.encode = function(doc)
    if doc.type == "djt" or doc.type == "djtd" then
        docs[#docs + 1] = doc
    end
    return encode(doc)
end
WC.send = function(json)
    if json:find('"type":"djt"', 1, true) or json:find('"type":"djtd"', 1, true) then
        return send(json)
    end
end

dofile(addon .. "WowCompanionQuests/Quests.lua")
if arg[2] == "unavailable" then ForeverDungeonJournal_NS = nil end
WC.snapshot("login")
if fixture then
    drain()
    return
end

assert(#docs == 1 and docs[1].type == "djt" and docs[1].ok)
assert(docs[1].why == "here" and docs[1].cur == 2 and docs[1].n == 3)
assert(docs[1].d[2][7] == 8100 and docs[1].tabs[2][1] == "quests")
step(0.25)
assert(#docs == 2 and docs[2].type == "djtd" and docs[2].k == 2 and docs[2].set == docs[1].set)
local boss, quest = docs[2].b[1], docs[2].q[1]
assert(boss[1] == "Vault Keeper" and boss[2] == 24 and boss[4] == 441)
assert(boss[5] == "ForeverDungeonJournal/Media/128/61")
assert(boss[3][1][2] == "Moonstone Band" and boss[3][1][5] == 8101)
assert(docs[2].b[2][6] == 8103)
assert(quest[5] == 0 and quest[7][1][4] == 8102 and quest[9].t == "Lantern Quay")
drain()
assert(#docs == 4 and docs[3].k == 1 and docs[4].k == 3)

-- A shift of quest state or instance refreshes immediately, independent of room capture.
local set = docs[1].set
inLog = true
event("QUEST_ACCEPTED")
drain()
assert(#docs == 8 and docs[5].set > set and docs[6].q[1][5] == 1)
completed = true
event("QUEST_TURNED_IN")
drain()
assert(#docs == 12 and docs[10].q[1][5] == 2)
instance, level = nil, 16
WC.snapshot("zone")
drain()
assert(#docs == 16 and docs[13].why == "level" and docs[13].cur == 1 and docs[14].k == 1)

-- A newer build invalidates the remainder of the in-flight older build.
instance = "Moonstone Vault"
WC.snapshot("manual")
step(0.25)
instance = "Tideglass Burrow"
WC.snapshot("manual")
drain()
assert(#docs == 22 and docs[19].type == "djt" and docs[20].k == 1)
for index = 20, 22 do assert(docs[index].set == docs[19].set) end

-- The Map and Quests guests still request the same cached journal.
now = now + 30
local wire = {}
C_Log.LogMessage = function(line) wire[#wire + 1] = line end
WC.snapshot("heartbeat")
drain()
assert(wire[1]:find('"type":"djt"', 1, true))
wire = {}
now = now + 30
WC.questGuests.hold("map")
drain()
assert(wire[1]:find('"type":"djt"', 1, true))
local published = #wire
WC.questGuests.hold("quests")
drain()
assert(#wire == published)
now = now + 30
WC.questGuests.hold("quests")
drain()
assert(#wire > published)

ForeverDungeonJournal_NS = nil
WC.snapshot("heartbeat")
drain()
assert(#docs == 23 and not docs[23].ok)
print("Dungeon Journal fixture passed")
