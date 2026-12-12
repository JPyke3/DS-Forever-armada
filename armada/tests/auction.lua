-- Run the bundled add-on with a changing auction under the same row.
local function noop() end
local now, bids, searches = 10, {}, 0
local offer = { auctionID = 9001, buyoutAmount = 12345, quantity = 1 }
GetTime = function() return now end
GetMoney = function() return 900000 end
C_Timer = { After = noop, NewTicker = noop }
SlashCmdList = {}
InCombatLockdown = function() return false end
CreateFrame = function() return setmetatable({}, { __index = function() return noop end }) end
WowCompanion = {
    CALL = pcall, S = function(f) local ok, v = pcall(f); if ok then return v end end,
    isPlain = function() return true end, send = noop, push = noop, encode = function(d) return d end,
}
Enum = { AuctionHouseError = { ItemNotFound = 4, HigherBid = 1 } }
C_AuctionHouse = {
    GetItemSearchResultInfo = function(_, i) if i == 3 then return offer end end,
    GetItemKeyInfo = function() return { isCommodity = false } end,
    PlaceBid = function(id, price) bids[#bids+1] = {id, price} end,
    SendSearchQuery = function() searches = searches + 1 end,
}
local file = assert(io.open("armada/assets/addons/WowCompanionInteract/Interact.lua"))
local chunk = file:read("*a") .. "\nreturn ON, ACT, AH"
file:close()
local on, act, ah = assert(loadstring(chunk))("WowCompanionInteract")
on.AUCTION_HOUSE_SHOW()
ah.key = { itemID = 501 }
local function tap(cmd)
    assert(act.qty("3"))
    return act[cmd]()
end
assert(tap("ahrow") == false) -- no row argument
assert(tap("ahlist"))
offer.auctionID = 9002
assert(not tap("ahlist") and #bids == 0, "a replacement auction must not be bought")
assert(tap("ahreview"))
offer.quantity = 2
assert(not tap("ahlist") and #bids == 0, "a changed quantity must not be accepted")
assert(tap("ahreview"))
offer.buyoutAmount = 20000
assert(not tap("ahlist") and #bids == 0, "a changed price must not be accepted")
assert(tap("ahreview"))
assert(not tap("ahreview") and #bids == 0, "repeating Review cannot confirm")
assert(tap("ahlist") and #bids == 1)
assert(bids[1][1] == 9002 and bids[1][2] == 20000)
assert(not tap("ahlist") and #bids == 1, "no second bid while waiting")
on.AUCTION_HOUSE_SHOW_ERROR(Enum.AuctionHouseError.ItemNotFound)
assert(ah.buyMsg.ok == false and ah.buyMsg.words == "Already sold" and searches == 1)
local reviewed, reason = tap("ahreview")
assert(not reviewed and reason == "Already sold" and #bids == 1 and searches == 1,
    "the sold listing must be refused while it is still in the game's results")

offer = { auctionID = 9003, buyoutAmount = 21000, quantity = 2 }
assert(not act.ahlist() and #bids == 1, "the sold attempt must not leave a row selected")
assert(tap("ahreview") and #bids == 1, "the next listing needs a new confirmation")
assert(tap("ahlist") and #bids == 2)
assert(bids[2][1] == 9003 and bids[2][2] == 21000)
on.AUCTION_HOUSE_SHOW_ERROR(Enum.AuctionHouseError.HigherBid)
assert(ah.buyMsg.ok == false and ah.buyMsg.words == "The game did not buy it" and searches == 2)
assert(tap("ahreview") and #bids == 2, "a refusal leaves the next listing eligible for review")
assert(not tap("ahreview") and #bids == 2 and searches == 2, "repeating Review after a refusal cannot confirm")
print("auction identity, quantity, price, review, sold retry and next-listing refusal checks passed")

-- Closing the game's window during a search must give Chat its composer back.
local borrowed
WowCompanion.chatField = {
    open = function(spec) borrowed = spec; return true end,
    close = function() borrowed = nil end,
}
assert(act.ahedit("text") and borrowed.name == "ahtext")
on.AUCTION_HOUSE_CLOSED()
assert(not borrowed, "the auction search still owns the Chat field")
print("closing Auction House releases the search field")
