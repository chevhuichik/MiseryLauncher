-- MISERY helpers: the local player, camera, HUD, inventory, traces, host/guest, and small math.
-- Everything is looked up fresh on each call and nothing is kept between ticks: a level change, a respawn or joining
-- a server replaces these objects, and a stale handle is how the old code crashed.
return function(Kit)
    local V = Kit.V
    local UEHelpers = require("UEHelpers")
    local NO_COLOR = { R = 0, G = 0, B = 0, A = 0 }

    function Kit.World()
        local ok, w = pcall(UEHelpers.GetWorld)
        return ok and V(w) and w or nil
    end
    function Kit.PC()
        local ok, pc = pcall(UEHelpers.GetPlayerController)
        return ok and V(pc) and pc or nil
    end
    function Kit.Pawn()
        local pc = Kit.PC()
        local p = pc and pc.Pawn
        return V(p) and p or nil
    end
    function Kit.Alive(o) return V(o) end
    -- the local player's HUD widget (BP_SGKController.PlayerHUD) or nil
    function Kit.HUD()
        local pc = Kit.PC()
        local h = pc and pc.PlayerHUD
        return V(h) and h or nil
    end
    -- the local player's inventory component (BP_PlayerInventory) or nil
    function Kit.Inventory()
        local pc = Kit.PC()
        local inv = pc and pc.BP_PlayerInventory
        return V(inv) and inv or nil
    end
    -- true when the inventory screen is closed, false when open, nil when there is no player
    function Kit.InventoryClosed()
        local inv = Kit.Inventory()
        if not inv then return nil end
        local ok, open = pcall(function() return inv.InventoryOpen end)
        if not ok then return nil end
        return open ~= true
    end

    -- the player's first-person camera (the pawn also has a third-person one, picked by mistake ~1/3 of spawns once)
    function Kit.Camera(pawn)
        pawn = pawn or Kit.Pawn()
        if not pawn then return nil end
        local ok, c = pcall(function() return pawn.FirstPersonCamera end)
        if ok and V(c) then return c end
        local key, any = pawn:GetAddress(), nil
        for _, cam in ipairs(FindAllOf("CameraComponent") or {}) do
            if V(cam) then
                local owner = cam:GetOwner()
                if V(owner) and owner:GetAddress() == key then
                    if cam:GetFName():ToString():find("FirstPerson", 1, true) then return cam end
                    any = any or cam
                end
            end
        end
        return any
    end

    -- line trace on the Visibility channel; returns the hit result table or nil
    function Kit.Trace(ctx, a, b, ignore, complex)
        local hit = {}
        local ok, got = pcall(function()
            return Kit.KSL():LineTraceSingle(ctx or Kit.World(), a, b, 0, complex == true, ignore or {}, 0, hit, true, NO_COLOR, NO_COLOR, 0)
        end)
        if ok and got then return hit end
    end

    -- network role of this game: "solo" (no server), "host" (listen server) or "guest" (joined someone)
    function Kit.NetMode()
        local w = Kit.World()
        local ok, m = pcall(function() return Kit.KSL():IsServer(w) end)
        if not ok then return "solo" end
        if not m then return "guest" end
        local players = 0
        for _, pc in ipairs(FindAllOf("BP_SGKController_C") or {}) do if V(pc) then players = players + 1 end end
        return players > 1 and "host" or "solo"
    end
    -- true on the host and in single player (this game decides; guests only show)
    function Kit.IsHost()
        local pc = Kit.PC()
        local ok, h = pcall(function() return pc:HasAuthority() end)
        return pc ~= nil and ok and h == true
    end
    function Kit.IsGuest() return Kit.PC() ~= nil and not Kit.IsHost() end

    -- the player's language: "ru", "en", "de"... from MiseryMenu/lang.txt if the player set one, else the game's own.
    -- Read at most every 5 s. Kit.Text(t) picks from { ru = "...", en = "..." }: this language, else English, else any.
    local langAt, langVal = -math.huge, nil
    function Kit.Lang()
        local now = os.clock()
        if langVal and now - langAt < 5 then return langVal end
        langAt = now
        local l
        local f = io.open("ue4ss/Mods/MiseryMenu/lang.txt", "r")
        if f then
            local s = (f:read("*l") or ""):lower():gsub("[^a-z]", "")
            f:close()
            if s ~= "" then l = s end
        end
        if not l then
            pcall(function()
                local v = Kit.Static("/Script/Engine.Default__KismetInternationalizationLibrary"):GetCurrentLanguage()
                v = type(v) == "string" and v or v:ToString()
                l = v:lower():match("^%a+")
            end)
        end
        langVal = l or langVal or "en"
        return langVal
    end
    function Kit.Text(t)
        if type(t) ~= "table" then return t end
        local v = t[Kit.Lang()]
        if v == nil then v = t.en end
        if v == nil then v = Kit.Config.Plain(t) end
        return v
    end

    -- small math
    function Kit.Clamp(x, a, b) if x < a then return a elseif x > b then return b end return x end
    function Kit.Lerp(a, b, k) return a + (b - a) * Kit.Clamp(k, 0, 1) end
    function Kit.Wrap(deg) return (deg + 180) % 360 - 180 end
    function Kit.Dist(a, b)
        local dx, dy, dz = a.X - b.X, a.Y - b.Y, (a.Z or 0) - (b.Z or 0)
        return math.sqrt(dx * dx + dy * dy + dz * dz)
    end
    -- frame-rate independent smoothing: move toward target with a half-life in seconds
    function Kit.Approach(cur, target, halfLife, dt)
        if halfLife <= 0 then return target end
        return target + (cur - target) * 0.5 ^ (dt / halfLife)
    end

    -- bodycam lens for mod HUD widgets: one full-screen RetainerBox in the game HUD canvas whose effect material
    -- bends what is inside like the scene. Widgets put into the inner canvas bend with the picture. Needs the
    -- material from the BetterSnow pak; without it the HUD canvas itself is returned. Found again every call.
    Kit.LENS_UI = "/Game/Mods/BetterSnow/M_BodycamFishUI.M_BodycamFishUI"
    function Kit.Lens(hud)
        hud = hud or Kit.HUD()
        local cp = V(hud) and hud.HUDCanvasPanel
        if not V(cp) then return nil end
        for i = 0, cp:GetChildrenCount() - 1 do
            local w = cp:GetChildAt(i)
            if V(w) and w:GetFName():ToString() == "MiseryLens" then
                local inner = w:GetChildAt(0)
                if V(inner) then return w, inner end
            end
        end
        local base = Kit.Asset(Kit.LENS_UI)
        if not base then return nil end
        local rb = StaticConstructObject(Kit.Find("/Script/UMG.RetainerBox"), hud.WidgetTree, FName("MiseryLens"))
        local inner = StaticConstructObject(Kit.Find("/Script/UMG.CanvasPanel"), hud.WidgetTree)
        rb:SetEffectMaterial(base); rb:SetTextureParameter(FName("Texture")); rb:SetRetainRendering(false)
        rb:SetContent(inner)
        rb:SetVisibility(3); inner:SetVisibility(3)          -- HitTestInvisible: never swallow inventory clicks
        local slot = cp:AddChildToCanvas(rb)
        slot:SetZOrder(-5)                                    -- above the helmet and gas mask overlays (-10)
        slot:SetAnchors({ Minimum = { X = 0, Y = 0 }, Maximum = { X = 1, Y = 1 } })
        slot:SetOffsets({ Left = 0, Top = 0, Right = 0, Bottom = 0 })
        return rb, inner
    end
    function Kit.LensCanvas(hud)
        hud = hud or Kit.HUD()
        local ok, _, inner = pcall(Kit.Lens, hud)
        if ok and V(inner) then return inner end
        return V(hud) and hud.HUDCanvasPanel or nil
    end
end
