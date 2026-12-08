-- MiseryKit core: the mod object, its scheduler and the guard around every piece of mod code.
--
-- One UE4SS mod = one Lua state, so every mod loads its own copy of the kit; nothing here is shared between mods
-- except through ModRef shared variables (settings change counter, duplicate check).
--
-- The rules this file enforces, each one learned from a real crash or freeze:
--   * mod code runs in named steps; an error, a slow run or an endless loop switches that step off, never the game
--   * a hook handler that does real work runs on the next tick, not inside the engine call that fired it
--   * every step writes its name to <mod>/step.txt before it runs and "idle" after, so a freeze names its culprit
--   * one tick never spends more than LIMITS.budgetMs on steps; the rest wait for the next tick
local Kit = {
    VERSION = 200,             -- compare with opts.needs; 200 = 2.0.0
    VERSION_TEXT = "2.0.0",
    LIMITS = {
        errors = 10,           -- errors before a step or hook is switched off
        slowMs = 40,           -- a run longer than this counts as slow
        slowRuns = 8,          -- slow runs in a row before the step is switched off
        instructions = 5e6,    -- Lua instructions in one run before it counts as an endless loop
        budgetMs = 6,          -- step time per tick; steps over it move to the next tick
        queue = 256,           -- deferred hook calls kept per mod; older ones are dropped
    },
}

-- a chunk is "ours" when it comes from shared/MiseryKit.lua or shared/MiseryKit/*.lua. The loop guard never fires
-- inside kit code, so the bookkeeping after a step always runs.
local function IsKit(src)
    return type(src) == "string" and (src:find("shared[/\\]MiseryKit[/\\%.]") ~= nil or src:find("^@MiseryKit[/\\%.]") ~= nil)
end
Kit.IsKitSource = IsKit

function Kit.V(o) return o ~= nil and type(o) ~= "boolean" and type(o) ~= "number" and o.IsValid ~= nil and o:IsValid() end
local V = Kit.V

local function Shared(key)
    local ok, v = pcall(function() return ModRef:GetSharedVariable(key) end)
    if ok then return v end
end
local function SetShared(key, v) pcall(function() ModRef:SetSharedVariable(key, v) end) end
Kit.Shared, Kit.SetShared = Shared, SetShared

local function Print(s) (rawget(_G, "MISERY_QuietPrint") or print)(s .. "\n") end
Kit.Print = Print

local Mod = {}
Mod.__index = Mod
Kit.ModClass = Mod

-- a mod that cannot start (kit too old): every method does nothing and returns the stand-in again, so chained calls
-- (M:Every(...):Off(), M:Data("x"):Get("k", 0)) still work; Get gives back its default
local function Dummy(name)
    local d
    d = setmetatable({ name = name, title = name, Dir = "ue4ss/Mods/" .. name, Log = function() end, Debug = function() end,
        Get = function(_, _, default) return default end, Keys = function() return {} end },
        { __index = function() return function() return d end end })
    d.Settings = d
    return d
end

local function Here()
    local src = debug.getinfo(3, "S")
    return src and src.source or "?"
end

-- Kit.Mod(name, opts) -> mod
--   opts.title, opts.description, opts.version, opts.author  shown in the in-game menu and the launcher
--   opts.config    table of defaults; settings write the live values into it
--   opts.settings  what the menu shows (see docs/settings.md)
--   opts.needs     lowest kit version this mod works with (200 = 2.0.0)
--   opts.tickMs    how often the scheduler runs (50 ms)
--   opts.debug     print M.Debug lines
function Kit.Mod(name, opts)
    opts = opts or {}
    assert(type(name) == "string" and name:match("^[%w_%-]+$"), "Kit.Mod: name must be the mod's folder name")
    if opts.needs and Kit.VERSION < opts.needs then
        Print(string.format("[%s] needs MiseryKit %d.%d or newer, this game has %s. Update MiseryKit; the mod stays off.",
            name, opts.needs // 100, opts.needs % 100 // 10, Kit.VERSION_TEXT))
        return Dummy(name)
    end
    local self = setmetatable({
        name = name, title = Kit.Config and Kit.Config.Plain(opts.title) or opts.title or name, opts = opts,
        Dir = "ue4ss/Mods/" .. name,
        steps = {}, hooks = {}, queue = {}, worldFns = {}, playerFns = {}, settingFns = {},
        depth = 0, first = 1,
    }, Mod)
    self.Log = function(s) Print("[" .. name .. "] " .. tostring(s)) end
    self.Debug = function(s) if self.debug then self.Log(s) end end
    self.debug = opts.debug == true

    -- two folders with the same mod name (an old copy left next to a Workshop one) both run and fight
    local key, me = "MiseryKit/mod/" .. name, Here()
    local other = Shared(key)
    if type(other) == "string" and other ~= me then
        self.Log("WARNING: another copy of this mod is running from " .. other .. "; remove one of them")
    end
    SetShared(key, me)

    self.Settings = { Poll = function() end }
    if opts.config then
        local ok, s = pcall(Kit.Config.New, {
            dir = self.Dir, title = opts.title or name, config = opts.config, settings = opts.settings or {},
            description = opts.description, version = opts.version, author = opts.author,
            onChange = function(k, new, old) self:Changed(k, new, old) end,
        })
        if ok and type(s) == "table" then self.Settings = s
        else self.Log("settings off (" .. tostring(s) .. "), defaults used") end
    end

    local f = io.open(self.Dir .. "/step.txt", "w")
    if f then f:setvbuf("no") end                            -- unbuffered: each mark is one small write
    self.stepFile = f
    LoopInGameThreadWithDelay(opts.tickMs or 50, function()
        local ok, err = pcall(self.Tick, self)
        if not ok then
            self.tickErrors = (self.tickErrors or 0) + 1
            if self.tickErrors <= 3 then self.Log("tick error: " .. tostring(err)) end
        end
        return false
    end)
    return self
end

function Mod:Mark(s)
    local f = self.stepFile
    if not f then return end
    pcall(function() f:seek("set"); f:write(string.format("%-48s %12.3f\n", s, os.clock())) end)
end

-- run fn guarded; returns ok, err, ms, runaway. A hook can fire inside a step (engine call -> Blueprint -> our hook):
-- only the outermost Run arms the loop guard, and the outer step's name goes back into step.txt afterwards.
function Mod:Run(label, fn, ...)
    self.depth = self.depth + 1
    local outer = self.label
    self.label = label
    self:Mark(label)
    if self.depth == 1 then
        self.runaway = false
        local limit = Kit.LIMITS.instructions
        local function Stop()
            if IsKit(debug.getinfo(2, "S").source) then return end
            error("runaway: more than " .. math.floor(limit) .. " Lua instructions", 2)
        end
        debug.sethook(function()
            if IsKit(debug.getinfo(2, "S").source) then return end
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

local function Judge(self, s, ok, err, ms, runaway)
    if runaway then                                          -- even if an inner pcall swallowed the error
        s.off = true
        self.Log(s.name .. " switched off: endless loop (" .. tostring(err) .. ")")
    elseif not ok then
        s.errors = s.errors + 1
        if s.errors <= 3 then self.Log(s.name .. " error: " .. tostring(err)) end
        if s.errors >= Kit.LIMITS.errors then
            s.off = true
            self.Log(s.name .. " switched off after " .. s.errors .. " errors; the rest of the mod keeps running")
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
Kit.Judge = Judge

-- M:Every(seconds, name, fn(now)) -> step. step:Off() / step:On() pause and resume it.
local Step = {}
Step.__index = Step
function Step:Off() self.paused = true end
function Step:On() self.paused = false; self.off = false; self.errors = 0; self.slow = 0 end
function Mod:Every(seconds, name, fn)
    if type(name) == "function" and fn == nil then name, fn = "step " .. (#self.steps + 1), name end
    if type(seconds) ~= "number" or type(fn) ~= "function" then
        error("Every/After(seconds, name, fn): got " .. type(seconds) .. ", " .. type(name) .. ", " .. type(fn), 3)
    end
    name = tostring(name)
    local s = setmetatable({ name = name, every = seconds, fn = fn, at = 0, errors = 0, slow = 0, off = false }, Step)
    self.steps[#self.steps + 1] = s
    return s
end
-- M:After(seconds, name, fn(now)): run once
function Mod:After(seconds, name, fn)
    local s = self:Every(0, name, fn)
    s.at, s.once = os.clock() + seconds, true
    return s
end

function Mod:OnWorld(fn) self.worldFns[#self.worldFns + 1] = fn end
function Mod:OnPlayer(fn) self.playerFns[#self.playerFns + 1] = fn end
function Mod:OnSettings(fn) self.settingFns[#self.settingFns + 1] = fn end
function Mod:Changed(k, new, old)
    for _, fn in ipairs(self.settingFns) do
        local ok, err = self:Run("settings", fn, k, new, old)
        if not ok then self.Log("settings handler error: " .. tostring(err)) end
    end
end

-- M:Hook(path, fn(ctx, ...)): fn runs INSIDE the engine call. Keep it tiny: read params, return.
-- M:OnHook(path, capture, handler): capture(ctx, ...) runs inside the call and returns plain values (numbers,
-- strings, paths); handler(...) gets them on the next tick, outside the call. Loading assets, spawning or tracing in
-- the hook itself froze the game once; OnHook makes the safe way the short way.
function Mod:Hook(path, fn, opts)
    local h = { path = path, fn = fn, post = opts and opts.post, bound = false, errors = 0 }
    self.hooks[#self.hooks + 1] = h
    self.hookAt = nil                                        -- try to bind on the next tick
    return h
end
function Mod:OnHook(path, capture, handler)
    local mod = self
    local label = "hook " .. (path:match(":(.+)$") or path)
    return self:Hook(path, function(ctx, ...)
        local args = capture and table.pack(capture(ctx, ...)) or { n = 0 }
        if capture and args[1] == nil and args.n <= 1 then return end   -- capture said "not interesting"
        local q = mod.queue
        if #q >= Kit.LIMITS.queue then table.remove(q, 1) end
        q[#q + 1] = { label = label, fn = handler, args = args }
    end)
end

local function BindHooks(self)
    for _, h in ipairs(self.hooks) do
        if not h.bound then
            local cb = function(ctx, ...)
                if h.errors >= Kit.LIMITS.errors then return end
                local ok, err = self:Run("hook " .. (h.path:match(":(.+)$") or h.path), h.fn, ctx, ...)
                if not ok then
                    h.errors = h.errors + 1
                    if h.errors <= 3 then self.Log("hook error: " .. tostring(err)) end
                    if h.errors == Kit.LIMITS.errors then self.Log("hook " .. h.path .. " ignored from now on") end
                end
            end
            if h.post then
                h.bound = pcall(RegisterHook, h.path, function() end, cb)
            else
                h.bound = pcall(RegisterHook, h.path, cb)
            end
            if h.bound then self.Debug("hooked " .. h.path) end
        end
    end
end

local function Drain(self, t0)
    local q = self.queue
    if #q == 0 then return end
    self.queue = {}
    local budget = Kit.LIMITS.budgetMs / 2000                -- half the tick: steps keep the other half
    for i, c in ipairs(q) do
        if os.clock() - t0 > budget then                     -- out of time: the rest waits, in order
            for j = #q, i, -1 do table.insert(self.queue, 1, q[j]) end
            return
        end
        local ok, err = self:Run(c.label, c.fn, table.unpack(c.args, 1, c.args.n))
        if not ok then self.Log(c.label .. " error: " .. tostring(err)) end
    end
end

local function Watch(self)
    local got, wa = pcall(function() local w = Kit.World(); return V(w) and w:GetAddress() or nil end)
    if got and wa ~= self.world then
        self.world, self.pawn = wa, nil
        for _, fn in ipairs(self.worldFns) do
            local ok, err = self:Run("world change", fn)
            if not ok then self.Log("world change error: " .. tostring(err)) end
        end
    end
    if #self.playerFns == 0 then return end
    local pawn = Kit.Pawn()
    local pa = pawn and pawn:GetAddress() or nil
    if pa ~= self.pawn then
        self.pawn = pa
        if pawn then
            for _, fn in ipairs(self.playerFns) do
                local ok, err = self:Run("player", fn, pawn)
                if not ok then self.Log("player handler error: " .. tostring(err)) end
            end
        end
    end
end

function Mod:Tick()
    local t0 = os.clock()
    pcall(function() self.Settings:Poll() end)
    if not self.hookAt or t0 - self.hookAt > 2 then self.hookAt = t0; pcall(BindHooks, self) end   -- Blueprints load late
    pcall(Watch, self)
    if self.input then pcall(self.input.Poll, self.input) end
    Drain(self, t0)
    if (self.spent or 0) > 32 then                           -- drop finished M:After steps now and then
        local keep = {}
        for _, s in ipairs(self.steps) do if not (s.once and s.at == math.huge) then keep[#keep + 1] = s end end
        self.steps, self.spent, self.first = keep, 0, 1
    end
    local n, budget = #self.steps, Kit.LIMITS.budgetMs / 1000
    if n == 0 then return end
    local start = self.first
    self.first = start % n + 1                              -- the step that waited longest goes first next time
    for i = 0, n - 1 do
        if os.clock() - t0 > budget then return end
        local s = self.steps[(start + i - 1) % n + 1]
        local now = os.clock()
        if not s.off and not s.paused and now >= s.at + s.every then
            s.at = s.once and math.huge or now
            if s.once then self.spent = (self.spent or 0) + 1 end
            Judge(self, s, self:Run(s.name, s.fn, now))
        end
    end
end

return Kit
