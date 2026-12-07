-- MiseryKit: small runtime for OUR mods (SnowTracks, BloodTrails, ...). It lives beside the Nexus ModdingFramework and
-- never patches it; settings still go through its ModConfigLib (MiseryCfg) so they show in the "МОДЫ" panel (MiseryMenu) and the launcher.
-- Each UE4SS mod has its own Lua state, so every mod gets its own copy; nothing here is shared between mods.
--
--   local Kit = require("MiseryKit")
--   local M = Kit.Mod("BloodTrails", { title = "Следы крови", description = "...", version = "1.0", config = C, settings = {...} })
--   M:Every(0.1, "drops", function(now) ... end)     -- guarded step
--   M:Hook("/Game/...:SGK Damage", function(ctx, ...) ... end)
--   M:OnWorld(function() ... end)                      -- after a level change
--
-- Guard per step: errors and slow runs are counted, the step is switched off (not the mod) after too many; a Lua loop that
-- never ends is cut by an instruction-count hook. A blocked engine call cannot be stopped from Lua: for that every step
-- writes its name to <mod>/step.txt before it runs and "idle" after, so after a freeze the file names the culprit.
local UEHelpers = require("UEHelpers")

local Kit = { VERSION = 1 }
local KIT_SRC = debug.getinfo(1, "S").source
local NO_COLOR = { R = 0, G = 0, B = 0, A = 0 }

function Kit.V(o) return o ~= nil and type(o) ~= "boolean" and o.IsValid ~= nil and o:IsValid() end
local V = Kit.V

-- UE4SS StaticFindObject is only safe when it FINDS the object (engine hash tables). On a miss it falls back to a scan
-- of the whole GUObjectArray that races the engine's loading and GC-purge threads: 7 crash dumps (12-06/07) all end in
-- Lua StaticFindObject -> FindObject -> ForEachUObject, with the missing path on the stack (a GC'd blood material ~64 s
-- after start, M_SnowPrint, a dead pawn, M_BodycamFish 9 s after start). So every lookup in our mods goes through this
-- guard: a path that missed is not looked up again for MISS_HOLD seconds, and each missed path is logged once so the
-- remaining miss sites show up in UE4SS.log. One miss can still crash; assets must use Kit.Asset (no scan at all).
local rawFind = StaticFindObject
local MISS_HOLD = 10
local missed, missCount, told = {}, 0, {}
local function Tell(kind, path)
    if told[path] then return end
    told[path] = true
    pcall(print, "[MiseryKit] " .. kind .. ": " .. path .. "\n")
end
function Kit.Find(path, ...)
    if type(path) ~= "string" or select("#", ...) > 0 then return rawFind(path, ...) end
    local m = missed[path]
    if m and os.clock() - m.t < MISS_HOLD then return m.o end   -- the invalid handle of the first miss: callers test V()
    local t0 = os.clock()
    local o = rawFind(path)
    if V(o) then
        missed[path] = nil
        -- found, but as slow as a scan (2+ ms here): the hash lookup may not know this path form. Diagnostic only.
        if os.clock() - t0 >= 0.002 then Tell("slow lookup (scan?)", path) end
        return o
    end
    if missCount > 400 then missed, missCount, told = {}, 0, {} end   -- dead mob/decal paths pile up
    if not m then missCount = missCount + 1 end
    missed[path] = { t = os.clock(), o = o }
    Tell("lookup miss (object scan)", path)
    return o
end
StaticFindObject = Kit.Find                                   -- this mod's Lua state only (each mod has its own)

local statics = {}
function Kit.Static(path)
    if not V(statics[path]) then statics[path] = StaticFindObject(path) end
    return V(statics[path]) and statics[path] or nil
end
function Kit.GS() return Kit.Static("/Script/Engine.Default__GameplayStatics") end
function Kit.KSL() return Kit.Static("/Script/Engine.Default__KismetSystemLibrary") end
function Kit.PC()
    local pc = UEHelpers.GetPlayerController()
    return V(pc) and pc or nil
end
-- LineTraceSingle by visibility; returns the hit struct or nil
function Kit.Trace(ctx, a, b, ignore)
    local hit = {}
    local ok, got = pcall(function() return Kit.KSL():LineTraceSingle(ctx, a, b, 0, false, ignore or {}, 0, hit, true, NO_COLOR, NO_COLOR, 0) end)
    if ok and got then return hit end
end
-- game asset by full object path, found again each call (GC frees an asset nothing in the level holds). The asset
-- registry goes first: the engine finds a loaded asset in its own locked hash, or loads it, and UE4SS never scans.
-- StaticFindObject first was the crash: the first lookup after GC freed the asset missed and scanned during the purge.
local missAt = {}
function Kit.Asset(path)
    if missAt[path] and os.clock() - missAt[path] < 10 then return nil end   -- not loadable now: look again in 10 s
    local o
    pcall(function()
        local pkg, name = path:match("^(.-)%.([^%.]+)$")
        o = Kit.Static("/Script/AssetRegistry.Default__AssetRegistryHelpers"):GetAsset({
            PackageName = UEHelpers.FindOrAddFName(pkg), AssetName = UEHelpers.FindOrAddFName(name) })
    end)
    if not V(o) then pcall(function() o = LoadAsset(path) end) end
    if not V(o) then o = StaticFindObject(path) end           -- last: an object that is no asset (guarded above)
    missAt[path] = not V(o) and os.clock() or nil
    return V(o) and o or nil
end
-- an object we made (a MID): keep its path, find it again each time for the same reason
function Kit.PathOf(o) local n = o:GetFullName(); return n:match("^%S+%s+(.+)$") or n end

local Mod = {}
Mod.__index = Mod

Kit.LIMITS = { errors = 10, slowMs = 40, slowRuns = 8, instructions = 5e6 }

function Kit.Mod(name, opts)
    opts = opts or {}
    local self = setmetatable({ name = name, steps = {}, hooks = {}, worldFns = {}, world = nil }, Mod)
    self.Dir = "ue4ss/Mods/" .. name
    self.Log = function(s) (rawget(_G, "MISERY_QuietPrint") or print)("[" .. name .. "] " .. tostring(s) .. "\n") end
    self.Settings = { Poll = function() end }
    if opts.settings then
        local ok, s = pcall(function() return require("MiseryCfg")(name, opts.title or name, opts.config, opts.settings,
            { description = opts.description, version = opts.version }) end)
        if ok and type(s) == "table" then self.Settings = s end
    end
    local f = io.open(self.Dir .. "/step.txt", "w")
    if f then f:setvbuf("no") end                            -- unbuffered: each mark is one small write, no flush call
    self.stepFile = f
    LoopInGameThreadWithDelay(opts.tickMs or 50, function() self:Tick(); return false end)
    return self
end

function Mod:Mark(s)
    local f = self.stepFile
    if not f then return end
    pcall(function() f:seek("set"); f:write(string.format("%-48s %12.3f\n", s, os.clock())) end)
end

-- run fn guarded; returns ok, err, ms, runaway. A hook can fire inside a step (engine call -> BP -> our hook): only the
-- outermost Run arms/clears the instruction guard, and the outer step's name is put back in step.txt afterwards.
function Mod:Run(label, fn, ...)
    self.depth = (self.depth or 0) + 1
    local outer = self.label
    self.label = label
    self:Mark(label)
    local limit = Kit.LIMITS.instructions
    if self.depth == 1 then
        self.runaway = false
        local function Stop()
            -- never inside this file: Run's own bookkeeping after the step must not be hit by it
            if debug.getinfo(2, "S").source == KIT_SRC then return end
            error("runaway: more than " .. limit .. " Lua instructions", 2)
        end
        debug.sethook(function()
            if debug.getinfo(2, "S").source == KIT_SRC then return end
            -- from now on fail at every instruction, so a pcall inside the loop cannot swallow it and keep spinning
            if not self.runaway then self.runaway = true; debug.sethook(Stop, "", 1) end
            Stop()
        end, "", limit)
    end
    local t0 = os.clock()
    local ok, err = pcall(fn, ...)
    local ms = (os.clock() - t0) * 1000
    self.depth = self.depth - 1
    self.label = outer
    if self.depth == 0 then debug.sethook(); self:Mark("idle") else self:Mark(outer) end
    return ok, err, ms, self.depth == 0 and self.runaway
end

function Mod:Every(seconds, name, fn)
    self.steps[#self.steps + 1] = { name = name, every = seconds, fn = fn, at = 0, errors = 0, slow = 0, off = false }
end
function Mod:OnWorld(fn) self.worldFns[#self.worldFns + 1] = fn end

local function Judge(self, s, ok, err, ms, runaway)
    if runaway then                                          -- even if an inner pcall swallowed the error
        s.off = true
        self.Log(s.name .. " switched off: runaway loop (" .. tostring(err) .. ")")
    elseif not ok then
        s.errors = s.errors + 1
        if s.errors <= 3 then self.Log(s.name .. " error: " .. tostring(err)) end
        if s.errors >= Kit.LIMITS.errors then
            s.off = true
            self.Log(s.name .. " switched off after " .. s.errors .. " error(s); the rest of the mod keeps running")
        end
    elseif ms > Kit.LIMITS.slowMs then
        s.slow = s.slow + 1
        if s.slow >= Kit.LIMITS.slowRuns then
            s.off = true
            self.Log(string.format("%s switched off: %d runs in a row over %d ms (last %.0f ms)", s.name, s.slow, Kit.LIMITS.slowMs, ms))
        end
    else
        s.slow = 0
    end
end

function Mod:Hook(path, fn)
    self.hooks[#self.hooks + 1] = { path = path, fn = fn, bound = false, errors = 0 }
end
local function BindHooks(self)
    for _, h in ipairs(self.hooks) do
        if not h.bound then
            h.bound = pcall(RegisterHook, h.path, function(ctx, ...)
                if h.errors >= Kit.LIMITS.errors then return end
                local ok, err = self:Run("hook " .. (h.path:match(":(.+)$") or h.path), h.fn, ctx, ...)
                if not ok then
                    h.errors = h.errors + 1
                    if h.errors <= 3 then self.Log("hook error: " .. tostring(err)) end
                    if h.errors == Kit.LIMITS.errors then self.Log("hook " .. h.path .. " ignored from now on") end
                end
            end)
            if h.bound then self.Log("hooked " .. h.path) end
        end
    end
end

function Mod:Tick()
    local now = os.clock()
    pcall(function() self.Settings:Poll() end)
    if not self.hookAt or now - self.hookAt > 2 then self.hookAt = now; pcall(BindHooks, self) end   -- BPs load late
    local got, wa = pcall(function() local w = UEHelpers.GetWorld(); return V(w) and w:GetAddress() or nil end)
    if got and wa ~= self.world then
        self.world = wa
        for _, fn in ipairs(self.worldFns) do
            local ok, err = self:Run("world change", fn)
            if not ok then self.Log("world change error: " .. tostring(err)) end
        end
    end
    for _, s in ipairs(self.steps) do
        if not s.off and now - s.at >= s.every then
            s.at = now
            Judge(self, s, self:Run(s.name, s.fn, now))
        end
    end
end


-- bodycam lens for our own HUD widgets: one full-screen RetainerBox in the game HUD canvas whose effect material
-- (M_BodycamFishUI, z_BetterSnow_P) bends what is inside like the scene. StatusBar and the REC overlay put their
-- widgets in the inner canvas; ImmersiveCamera drives the strength. Found again every call, never cached.
-- Returns the retainer and the inner canvas, or nil (no material: callers fall back to HUDCanvasPanel).
Kit.LENS_UI = "/Game/Mods/BetterSnow/M_BodycamFishUI.M_BodycamFishUI"
function Kit.Lens(hud)
    local cp = V(hud) and hud.HUDCanvasPanel
    if not V(cp) then return nil end
    local n = cp:GetChildrenCount()
    for i = 0, n - 1 do
        local w = cp:GetChildAt(i)
        if V(w) and w:GetFName():ToString() == "MiseryLens" then
            local inner = w:GetChildAt(0)
            if V(inner) then return w, inner end
        end
    end
    local base = Kit.Asset(Kit.LENS_UI)
    if not base then return nil end
    local rb = StaticConstructObject(StaticFindObject("/Script/UMG.RetainerBox"), hud.WidgetTree, FName("MiseryLens"))
    local inner = StaticConstructObject(StaticFindObject("/Script/UMG.CanvasPanel"), hud.WidgetTree)
    rb:SetEffectMaterial(base); rb:SetTextureParameter(FName("Texture")); rb:SetRetainRendering(false)
    rb:SetContent(inner)
    rb:SetVisibility(3); inner:SetVisibility(3)          -- HitTestInvisible: never swallow inventory clicks
    local slot = cp:AddChildToCanvas(rb)
    slot:SetZOrder(-5)                                    -- above the helmet/gas-mask overlays (-10)
    slot:SetAnchors({ Minimum = { X = 0, Y = 0 }, Maximum = { X = 1, Y = 1 } })
    slot:SetOffsets({ Left = 0, Top = 0, Right = 0, Bottom = 0 })
    return rb, inner
end
function Kit.LensCanvas(hud)
    local ok, _, inner = pcall(Kit.Lens, hud)
    if ok and V(inner) then return inner end
    return hud.HUDCanvasPanel
end

return Kit
