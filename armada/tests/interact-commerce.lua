-- Run from the repository root with luajit armada/tests/interact-commerce.lua.
local function noop() end
local now, combat, events, commands, ack = 0, false, {}, {}, nil
GetTime = function() return now end
InCombatLockdown = function() return combat end
CreateFrame = function()
    return setmetatable({
        SetScript = function(self, name, fn) self[name] = fn end,
        RegisterEvent = function(self, name) events[name] = self end,
    }, { __index = function() return noop end })
end
C_Timer = { After = noop, NewTicker = noop }
SlashCmdList = {}
dofile("armada/assets/addons/WowCompanion/Safety.lua")
local wc = WowCompanion
wc.push, wc.send, wc.encode = noop, function(doc) ack = doc end, function(doc) return doc end
wc.pad = {
    rows = { iqty = 29 }, retain = noop, describe = noop,
    slotFor = function(row, cmd)
        if row == "ibuy" then commands[#commands + 1] = cmd; return #commands - 1 end
    end,
}
local file = assert(io.open("armada/assets/addons/WowCompanionInteract/Interact.lua"))
local nav, assign, dispatch = assert(loadstring(file:read("*a") .. "\nreturn N, assignSlots, dispatch"))()
file:close()
local function fire(name)
    local f = assert(events[name], name)
    f:OnEvent(name)
end
local function press(cmd)
    ack = nil
    dispatch(cmd)
    assert(ack and ack.iv == "i194" and ack.cmd == cmd)
    return ack
end

local reads, offered, picked = 0, 0
BIND_TRADE_TIME_REMAINING = "You may trade this item for the next %s."
local tip = "You may trade this item for the next 1 hour 52 min."
C_TooltipInfo = { GetBagItem = function(_, s)
    reads = reads + 1
    return { lines = { { leftText = "Soulbound" }, { leftText = s == 2 and tip or "Sell price" } } }
end }
C_Container = {
    GetContainerNumSlots = function(b) return b == 0 and 3 or 0 end,
    GetContainerItemInfo = function(_, s) return { itemID = 100 + s, isBound = s ~= 1 } end,
    PickupContainerItem = function(_, s) picked = s end,
}
CursorHasItem = function() return false end
ClickTradeButton = function(k) assert(k == 1 and picked == 2); offered = offered + 1 end
fire("TRADE_SHOW")
local trade = nav.trd.collect()
assert(#trade.bags == 2 and trade.bags[1].id == 101 and trade.bags[2].id == 102)
assert(trade.bags[2].lt == "1 hour 52 min" and not trade.bags[2].bound)
assert(reads == 2)
nav.trd.collect()
assert(reads == 2)
now = 60
nav.trd.collect()
assert(reads == 4)
BIND_TRADE_TIME_REMAINING = "Encore %1$s pour échanger cet objet."
tip = "Encore 12 min pour échanger cet objet."
fire("BAG_UPDATE_DELAYED")
trade = nav.trd.collect()
assert(reads == 6 and trade.bags[2].lt == "12 min")
assign({ trade = trade })
local add = commands[trade.bags[2].slot + 1]
assert(press(add).ok and offered == 1)
tip = "Soulbound"
assert(not press(add).ok and offered == 1)
fire("BAG_UPDATE_DELAYED")
assert(#nav.trd.collect().bags == 1)
fire("TRADE_CLOSED")
assert(not press(add).ok)
print("Localized loot timers, cache expiry, bag updates and trade offers passed.")

local purse, reals, tokens, price, rate, left, item = 50000, 300, 4, 20000, 10, -1, 7002
local confirms, buys, ask, button, count = 0, 0, true
GetMoney = function() return purse end
GetMerchantNumItems = function() return 2 end
GetMerchantItemID = function(i) return i == 1 and 7001 or item end
GetMerchantItemLink = function(i) return "|Hitem:" .. GetMerchantItemID(i) .. "|h[Reward]|h" end
GetMerchantItemMaxStack = function() return 20 end
GetMerchantItemCostInfo = function() return 2 end
GetMerchantItemCostItem = function(_, k)
    if k == 1 then return 4600001, rate, "|Hcurrency:3149:0|h[Undermine Real]|h", "Undermine Real" end
    return 133784, 2, "|Hitem:8888::|h[Gold Token]|h"
end
C_CurrencyInfo = { GetCurrencyInfo = function(id) assert(id == 3149); return { quantity = reals } end }
C_Item = { GetItemCount = function(id) assert(id == 8888); return tokens end }
C_MerchantFrame = {
    GetItemInfo = function(i)
        return { name = "Reward", texture = 901, price = i == 1 and 1000 or price, stackCount = 5,
                 isPurchasable = true, numAvailable = left, hasExtendedCost = i == 2 }
    end,
    IsMerchantItemRefundable = function() return false end,
}
StaticPopup1 = { IsShown = function(self) return self.shown end, which = "CONFIRM_PURCHASE_TOKEN_ITEM" }
BuyMerchantItem = function(i, n) buys = buys + 1; assert(i == 1 and not n) end
MerchantFrame_ConfirmExtendedItemCost = function(b, n)
    confirms, button, count = confirms + 1, b, n
    StaticPopup1.shown = ask
end
fire("MERCHANT_SHOW")
local m = nav.mer.collect()
assign({ merchant = m })
local costs = m.items[2].costs
assert(not m.items[1].costs and costs[1].cur == 3149 and costs[1].have == 300 and costs[1].icon == 4600001)
assert(costs[2].id == 8888 and costs[2].name == "Gold Token" and costs[2].have == 4)
local buy = commands[m.items[2].slot + 1]
local function order(k)
    dispatch("qty " .. k)
    return press(buy)
end
local result = order(1)
assert(result.ok and result.why == "asks" and not result.n and buys == 0 and confirms == 1)
assert(button:GetID() == 2 and button.link == GetMerchantItemLink(2) and button.price == price)
assert(button.texture == 901 and button.count == 5 and count == nil and button.showNonrefundablePrompt == nil)
assert(not order(1).ok and confirms == 1)
StaticPopup1.shown, ask = false, false
reals = 19
fire("CURRENCY_DISPLAY_UPDATE")
assert(nav.mer.collect().items[2].costs[1].have == 19)
assert(order(2).why == "not enough Undermine Real")
reals, tokens = 20, 3
assert(order(2).why == "not enough Gold Token")
tokens, purse = 4, 39999
assert(order(2).why == "not enough money")
purse, left = 50000, 1
assert(not order(2).ok)
left = 0
assert(not order(1).ok)
left = -1
assert(not order(5).ok)
item = 7003
assert(not order(1).ok)
item, price = 7002, price + 1
assert(not order(1).ok)
price, rate = price - 1, rate + 1
assert(not order(1).ok)
rate, combat = rate - 1, true
assert(not order(1).ok)
combat = false
dispatch("qty 2")
now = now + 4
assert(not press(buy).ok and not press(buy).ok and confirms == 1)
result = order(2)
assert(result.ok and result.n == 10 and count == 10 and confirms == 2 and buys == 0)
dispatch("qty 1")
assert(press(commands[m.items[1].slot + 1]).ok and buys == 1)
MerchantFrame_ConfirmExtendedItemCost = nil
assert(not order(1).ok and buys == 1)
fire("MERCHANT_CLOSED")
assert(not order(1).ok)
print("Mixed costs, quantities, changed offers, ordinary money and native confirmation passed.")
