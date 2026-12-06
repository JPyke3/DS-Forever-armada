local WC = _G.WowCompanion
if type(WC) ~= "table" or type(WC.emit) ~= "function" or type(Screenshot) ~= "function"
    or not (UIParent and C_Timer and type(C_Timer.After) == "function") then return end

local COLORS = { { 1, 0, 0 }, { 0, 1, 0 }, { 0, 0, 1 }, { 1, 1, 1 } }
local MAX_TOKEN = 4294967295
local TIMEOUT = 4
local MODEL_SETTLE = 0.25

local function createStage()
    local mask = CreateFrame("Frame", nil, UIParent)
    mask:Hide()
    mask:SetAllPoints(UIParent)
    mask:SetFrameStrata("TOOLTIP")
    mask:SetFrameLevel(10000)
    mask:SetIgnoreParentAlpha(true)
    mask:EnableMouse(true)
    local background = mask:CreateTexture(nil, "BACKGROUND")
    background:SetAllPoints()
    background:SetColorTexture(0.04, 0.05, 0.07, 1)

    local model = CreateFrame("PlayerModel", nil, mask)
    assert(type(model.SetUnit) == "function" and type(model.ClearModel) == "function"
        and type(model.GetModelFileID) == "function" and type(model.SetCamera) == "function")
    local marker = {}
    for i = 1, 16 do marker[i] = mask:CreateTexture(nil, "ARTWORK") end
    for _, event in ipairs({ "SCREENSHOT_SUCCEEDED", "SCREENSHOT_FAILED", "PLAYER_ENTERING_WORLD",
        "PLAYER_LEAVING_WORLD", "LOADING_SCREEN_ENABLED", "LOADING_SCREEN_DISABLED", "PLAYER_REGEN_DISABLED" }) do
        assert(mask:RegisterEvent(event) ~= false)
    end
    return mask, model, marker
end

local supported, mask, model, marker = pcall(createStage)
if not supported then return end

local token = math.random(0, 65535) * 65536 + math.random(0, 65535)
local function nextToken()
    token = token % MAX_TOKEN + 1
    return token
end

local function place(token)
    local height = UIParent:GetHeight()
    local width = height * 0.42
    if height <= 0 or UIParent:GetWidth() < width then return false end
    model:ClearAllPoints()
    model:SetPoint("TOP", mask, "TOP", 0, -height * 0.20)
    model:SetSize(width, height * 0.64)
    for i, tex in ipairs(marker) do
        local color = COLORS[token % 4 + 1]
        tex:ClearAllPoints()
        tex:SetPoint("TOPLEFT", mask, "TOP", width * ((i - 1) / 16 - 0.5), -height * 0.16)
        tex:SetSize(width / 16, height * 0.04)
        tex:SetColorTexture(color[1], color[2], color[3], 1)
        token = math.floor(token / 4)
    end
    return true
end

local world, loading = false, false
local pending
local awaitingScreenshot = false

local function allowed()
    return world and not loading and UIParent:IsVisible() and not InCombatLockdown()
        and not UnitAffectingCombat("player")
end

local function finish(success)
    local capture = pending
    pending = nil
    mask:Hide()
    pcall(model.ClearModel, model)
    capture.report(success and { token = capture.token } or false)
end

local function update()
    local capture = pending
    if not capture then return end
    if not allowed() then finish(false); return end

    if capture.phase == "model" then
        local file = model:GetModelFileID()
        if type(file) ~= "number" or file <= 0 then
            capture.readyAt = nil
            return
        end
        local now = GetTime()
        capture.readyAt = capture.readyAt or now
        if now - capture.readyAt < MODEL_SETTLE then return end
        model:SetCamera(1)
        capture.phase = "next_frame"
    elseif capture.phase == "next_frame" then
        capture.phase = "screenshot"
        awaitingScreenshot = true
        if not pcall(Screenshot) then
            awaitingScreenshot = false
            finish(false)
        end
    end
end

mask:SetScript("OnUpdate", function()
    if not pcall(update) and pending then finish(false) end
end)
mask:SetScript("OnHide", function() if pending then finish(false) end end)
mask:SetScript("OnEvent", function(_, event)
    if event == "PLAYER_ENTERING_WORLD" then
        world = true
    elseif event == "PLAYER_LEAVING_WORLD" then
        world = false
    elseif event == "LOADING_SCREEN_ENABLED" then
        loading = true
    elseif event == "LOADING_SCREEN_DISABLED" then
        loading = false
    end

    if event == "SCREENSHOT_SUCCEEDED" or event == "SCREENSHOT_FAILED" then
        if not awaitingScreenshot then return end
        awaitingScreenshot = false
        if pending then finish(event == "SCREENSHOT_SUCCEEDED" and allowed()) end
    elseif pending and event ~= "PLAYER_ENTERING_WORLD" and event ~= "LOADING_SCREEN_DISABLED" then
        finish(false)
    end
end)
for _, event in ipairs({ "UI_SCALE_CHANGED", "DISPLAY_SIZE_CHANGED" }) do
    pcall(mask.RegisterEvent, mask, event)
end

WC.captureCharacterPortrait = function(report)
    if pending then return end
    if awaitingScreenshot or not allowed() then report(false); return end

    local capture = { token = nextToken(), phase = "model", report = report }
    pending = capture
    local ok, started = pcall(function()
        if not place(capture.token) then return false end
        mask:Show()
        return model:SetUnit("player", false, true) ~= false
    end)
    if pending ~= capture then return end
    if not ok or not started then finish(false); return end
    C_Timer.After(TIMEOUT, function() if pending == capture then finish(false) end end)
end
