-- Finding engine objects without crashing the game.
--
-- UE4SS StaticFindObject is only safe when it FINDS the object (engine hash tables). On a miss it falls back to a scan
-- of the whole object array, and that scan races the engine's loading and garbage-collection threads. Seven crash
-- dumps all ended there, each with the missing path on the stack (a collected material ~64 s after start, a dead
-- pawn, an overlay material 9 s after start). So:
--   * Kit.Find  looks a path up, and a path that missed is not looked up again for 10 s; each miss is logged once
--   * Kit.Asset gets assets through the asset registry first, which never scans
--   * keep paths, not objects: Kit.PathOf(obj) now, Kit.Find(path) on the next tick
return function(Kit)
    local V = Kit.V
    local UEHelpers = require("UEHelpers")
    local rawFind = StaticFindObject
    Kit.MISS_HOLD = 10
    local missed, missCount, told = {}, 0, {}

    local function Tell(kind, path)
        if told[path] then return end
        told[path] = true
        Kit.Print("[MiseryKit] " .. kind .. ": " .. path)
    end

    function Kit.Find(path, ...)
        if type(path) ~= "string" or select("#", ...) > 0 then return rawFind(path, ...) end
        local m = missed[path]
        if m and os.clock() - m.t < Kit.MISS_HOLD then return m.o end   -- the invalid handle of the first miss
        local t0 = os.clock()
        local o = rawFind(path)
        if V(o) then
            missed[path] = nil
            -- found, but as slow as a scan: the hash lookup may not know this spelling of the path. Diagnostic only.
            if os.clock() - t0 >= 0.002 then Tell("slow lookup (scan?)", path) end
            return o
        end
        if missCount > 400 then missed, missCount, told = {}, 0, {} end -- paths of dead actors pile up
        if not m then missCount = missCount + 1 end
        missed[path] = { t = os.clock(), o = o }
        Tell("lookup miss (object scan)", path)
        return o
    end
    -- this Lua state only: older code in the same mod that calls StaticFindObject gets the guard too
    StaticFindObject = Kit.Find

    -- default objects (CDOs) and other objects that live as long as the game: cached while valid
    local statics = {}
    function Kit.Static(path)
        if not V(statics[path]) then statics[path] = Kit.Find(path) end
        return V(statics[path]) and statics[path] or nil
    end
    function Kit.GS() return Kit.Static("/Script/Engine.Default__GameplayStatics") end
    function Kit.KSL() return Kit.Static("/Script/Engine.Default__KismetSystemLibrary") end
    function Kit.KML() return Kit.Static("/Script/Engine.Default__KismetMathLibrary") end
    function Kit.KMatL() return Kit.Static("/Script/Engine.Default__KismetMaterialLibrary") end
    function Kit.WBL() return Kit.Static("/Script/UMG.Default__WidgetBlueprintLibrary") end
    function Kit.Class(path) return Kit.Static(path) end

    -- an asset by full object path ("/Game/X/M_Foo.M_Foo"), found again on every call: the garbage collector frees an
    -- asset nothing in the level holds, so a cached handle goes stale. A path that could not be loaded is not tried
    -- again for 10 s.
    local missAt = {}
    function Kit.Asset(path)
        if missAt[path] and os.clock() - missAt[path] < 10 then return nil end
        local o
        pcall(function()
            local pkg, name = path:match("^(.-)%.([^%.]+)$")
            o = Kit.Static("/Script/AssetRegistry.Default__AssetRegistryHelpers"):GetAsset({
                PackageName = UEHelpers.FindOrAddFName(pkg), AssetName = UEHelpers.FindOrAddFName(name) })
        end)
        if not V(o) then pcall(function() o = LoadAsset(path) end) end
        if not V(o) then o = Kit.Find(path) end            -- last: an object that is no asset (guarded above)
        missAt[path] = not V(o) and os.clock() or nil
        return V(o) and o or nil
    end

    -- the path of an object, to find it again later instead of holding it
    function Kit.PathOf(o)
        local n = o:GetFullName()
        return n:match("^%S+%s+(.+)$") or n
    end
end
