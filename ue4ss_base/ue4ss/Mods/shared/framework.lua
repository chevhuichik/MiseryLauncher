return function(need)
    local src = ((debug.getinfo(2, "S").source or ""):gsub("^@", ""):gsub("\\", "/"))
    local mods, mod = src:match("^(.*)/([^/]+)/Scripts/[^/]+$")
    mods, mod = mods or "ue4ss/Mods", mod or "a mod"
    local lib = mods .. "/ModdingFramework/lib/"
    package.path = lib .. "?/?.lua;" .. lib .. "?.lua;" .. package.path

    local oldUE4SS = not LoopInGameThreadAfterFrames
    local ok, Kit = false, nil
    if not oldUE4SS then ok, Kit = pcall(require, "ModKit") end
    local problem = nil
    if oldUE4SS then
        problem = mod .. " needs a newer UE4SS (experimental 3.0.1-1145 or later, UE4SS.zip): "
            .. "this UE4SS has no LoopInGameThreadAfterFrames"
    elseif not ok or type(Kit) ~= "table" then
        problem = mod .. " needs the Modding Framework mod: install ModdingFramework"
        if ok == false and not tostring(Kit):find("module 'ModKit' not found", 1, true) then
            problem = mod .. ": the Modding Framework didn't load (" .. tostring(Kit) .. ")"
        end
    elseif (Kit.VERSION or 0) < need then
        local have = Kit.VERSION or 0
        if have < 141 then
            local f = io.open(mods .. "/ModdingFramework/Scripts/main.lua", "r")
            local text = f and f:read("*a") or ""
            if f then f:close() end
            have = text:match('"ModdingFramework"%s*,%s*{%s*version%s*=%s*"(%d+)"') or "an older one"
        end
        problem = string.format("%s needs Modding Framework %d or newer (installed: %s): update ModdingFramework",
            mod, need, have)
    end
    if not problem then return Kit end

    print("[" .. mod .. "] " .. problem .. "\n")
    local marker = mods .. "/ModdingFramework.notice"
    local old = problem:find("or newer", 1, true) ~= nil
    local have = old and problem:match("installed: (%d+)") or nil
    pcall(function()
        local f = io.open(marker, "a")
        if f then f:write(os.time() .. " " .. mod .. "\n"); f:close() end
    end)
    local function Names()
        local names, seen, shown = {}, {}, false
        local f = io.open(marker, "r")
        if f then
            for line in f:lines() do
                local t, name = line:match("^(%d+) (.+)$")
                t = tonumber(t)
                if t and os.time() - t < 120 then
                    if name == "*shown*" then shown = os.time() - t < 60
                    elseif not seen[name] then seen[name] = true; names[#names + 1] = name end
                end
            end
            f:close()
        end
        table.sort(names)
        return names, shown
    end
    local function List(names)
        if #names <= 2 then return table.concat(names, " and ") end
        return names[1] .. ", " .. names[2] .. " and " .. (#names - 2) .. " more"
    end
    local TEXT = nil
    local function Text(names)
        local who, verb = List(names), (#names == 1 and "needs" or "need")
        if oldUE4SS then
            return { title = "UE4SS UPDATE REQUIRED",
                desc = string.format("%s %s a newer UE4SS (experimental 3.0.1-1145 or later). This UE4SS is too old, so %s won't run.",
                    who, verb, #names == 1 and "it" or "they"),
                sub = "Install the UE4SS that comes with the MISERY mods (UE4SS.zip), then restart." }
        end
        if old then
            return { title = "UPDATE REQUIRED",
                desc = string.format("%s %s Modding Framework %d or newer. You have %s, so %s won't run.",
                    who, verb, need, have and ("version " .. have) or "an older version", #names == 1 and "it" or "they"),
                sub = "Update Modding Framework, then restart." }
        end
        return { title = "MOD REQUIRED",
            desc = string.format("%s %s the Modding Framework mod. It isn't installed, so %s won't run.",
                who, verb, #names == 1 and "it" or "they"),
            sub = "Install Modding Framework, then restart." }
    end
    local DIALOG = "/Game/SurvivalGameKitV2/Blueprints/Widgets/BP_AreYouSureMenu"
    local OK_EVENT = DIALOG .. ".BP_AreYouSureMenu_C:BndEvt__YesButton_K2Node_ComponentBoundEvent_1_OnButtonClickedEvent__DelegateSignature"
    local done, failed, popup = false, false, nil
    local function ScreenUp()
        for _, cls in ipairs({ "BP_MainMenu_C", "BP_PESHUD_C" }) do
            for _, w in ipairs(FindAllOf(cls) or {}) do
                local ok, v = pcall(function() return w:IsInViewport() end)
                if ok and v then return true end
            end
        end
        return false
    end
    local function Show()
        local cls = StaticFindObject("/Script/AssetRegistry.Default__AssetRegistryHelpers"):GetAsset({
            PackageName = FName(DIALOG), AssetName = FName("BP_AreYouSureMenu_C") })
        local pc = FindFirstOf("PlayerController")
        local w = StaticFindObject("/Script/UMG.Default__WidgetBlueprintLibrary"):Create(pc, cls, pc)
        w.WarningTitle = FText(TEXT.title)
        w.WarningSubTitle = FText(TEXT.sub)
        w.WarningDescription = FText(TEXT.desc)
        w:UpdateAreYouSureMenu()
        pcall(function() w.WarningDescriptionText:SetAutoWrapText(true) end)
        pcall(function() w.WarningSubtitleText:SetAutoWrapText(true) end)
        pcall(function() w.YesButton:GetChildAt(0):SetText(FText("OK")) end)
        pcall(function() w.NoButton:GetParent():SetVisibility(1) end)
        pcall(function()
            local child, box = w.YesButton, w.YesButton:GetParent()
            while box and box:IsValid() and not box:GetClass():GetFName():ToString():find("HorizontalBox") do
                child, box = box, box:GetParent()
            end
            if not (box and box:IsValid()) then return end
            for i = box:GetChildrenCount() - 1, 0, -1 do
                local c = box:GetChildAt(i)
                if c:GetAddress() ~= child:GetAddress() then pcall(function() c:SetVisibility(1) end) end
            end
            pcall(function() child.Slot:SetPadding({ Left = 0, Top = 0, Right = 0, Bottom = 0 }) end)
            pcall(function() box.Slot:SetHorizontalAlignment(2) end)
        end)
        pcall(function() w:SetRenderScale({ X = 1.35, Y = 1.35 }) end)
        w:AddToViewport(1000)
        popup = w
        pcall(function()
            RegisterHook(OK_EVENT, function(ctx)
                pcall(function() local d = ctx:get(); if popup and d:GetAddress() == popup:GetAddress() then d:RemoveFromParent() end end)
            end)
        end)
    end
    local function Try()
        if done then return end
        local ok, err = pcall(function()
            if not ScreenUp() then return end
            done = true
            local names, shown = Names()
            if shown then return end
            local f = io.open(marker, "a")
            if f then f:write(os.time() .. " *shown*\n"); f:close() end
            TEXT = Text(#names > 0 and names or { mod })
            Show()
            print("[" .. mod .. "] told the player: " .. problem .. "\n")
        end)
        if not ok and not failed then failed = true; print("[" .. mod .. "] couldn't show the popup: " .. tostring(err) .. "\n") end
    end
    if not oldUE4SS then
        LoopInGameThreadAfterFrames(30, Try)
    elseif LoopAsync and ExecuteInGameThread then
        local busy = false
        LoopAsync(500, function()
            if done then return true end
            if not busy then
                busy = true
                ExecuteInGameThread(function() Try(); busy = false end)
            end
            return false
        end)
    end
    error(problem, 0)
end
