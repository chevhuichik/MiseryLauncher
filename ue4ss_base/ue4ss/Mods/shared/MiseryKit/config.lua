-- Settings: one config.ini per mod, read by the mod, the in-game mods menu and the launcher.
--
-- File format (plain INI, safe to edit by hand):
--   ; @title Snow                       name shown in the menu
--   ; @desc  Deep snow with footprints  one-line description
--   ; @version 1.2
--   ; @help Depth How deep the snow is   long explanation, shown on hover
--   ; @category 1 Look                   the next setting belongs to this group (number = group order)
--   ; @number 0 100 5 Depth (cm)         min max step label
--   Depth=40
--   ; @bool Footprints
--   Footprints=true
--   ; @icon T_Icon_Snow Footprints       a switch drawn as a picture
-- Lines the menu does not know are kept as comments. config.default.ini holds the mod's own defaults ("reset").
--
-- Live changes: whoever writes a value bumps the shared counter MISERY_ConfigWrites; every mod's Poll sees it and
-- re-reads its file at once. A hand edit is picked up within POLL_SECONDS.
return function(Kit)
    local C = {}
    Kit.Config = C
    C.POLL_SECONDS = 2

    -- patterns spell out the space characters: %s follows the C locale, and in some locales byte 0xA0 (the second
    -- half of Cyrillic "Р" in UTF-8) counts as a space, which cut Russian labels in half
    -- A text can be a string or a table of translations, { ru = "...", en = "..." }. config.ini keeps one plain line
    -- per text (Russian, else English, else any), so older readers see what they always saw; the other languages go
    -- to "; @tr <lang> <what> ..." lines that only translation-aware readers use.
    local function Plain(v)
        if type(v) ~= "table" then return v end
        if v.ru ~= nil then return v.ru end
        if v.en ~= nil then return v.en end
        local keys = {}
        for k in pairs(v) do keys[#keys + 1] = tostring(k) end
        table.sort(keys)
        return v[keys[1]]
    end
    C.Plain = Plain
    local function Others(v, fn)
        if type(v) ~= "table" then return end
        local plain, langs = Plain(v), {}
        for k in pairs(v) do if type(k) == "string" and k:match("^%a+$") then langs[#langs + 1] = k end end
        table.sort(langs)
        for _, l in ipairs(langs) do if v[l] ~= plain then fn(l, v[l]) end end
    end

    local function Trim(s) return (s:gsub("^[ \t\r\n]+", ""):gsub("[ \t\r\n]+$", "")) end
    local function Lines(text)
        local out = {}
        for line in ((text or ""):gsub("\r", "") .. "\n"):gmatch("(.-)\n") do out[#out + 1] = line end
        if out[#out] == "" then out[#out] = nil end
        return out
    end

    function C.Format(v)
        if type(v) == "boolean" then return v and "true" or "false" end
        if type(v) == "number" then
            if v == math.floor(v) and math.abs(v) < 1e15 then return string.format("%d", v) end
            return (string.format("%.4f", v):gsub("0+$", ""):gsub("%.$", ""))
        end
        return tostring(v)
    end

    function C.Convert(kind, raw, fallback)
        if raw == nil then return fallback end
        if kind == "bool" then
            local l = raw:lower()
            if l == "true" or l == "1" or l == "on" or l == "yes" then return true end
            if l == "false" or l == "0" or l == "off" or l == "no" then return false end
            return fallback
        elseif kind == "number" then
            local n = tonumber(raw)
            if n == nil or n ~= n or n == math.huge or n == -math.huge then return fallback end
            return n
        end
        return raw
    end

    local function Raw(path)
        local f = io.open(path, "r")
        if not f then return nil end
        local t = f:read("a")
        f:close()
        return t
    end
    -- a crash between WriteText's two renames leaves only the .bak copy: read that one then
    local function ReadText(path) return Raw(path) or Raw(path .. ".bak") end
    C.ReadText = ReadText

    -- write through a temp file and a rename, so a crash mid-write never leaves half a config
    function C.WriteText(path, text)
        local tmp = path .. ".tmp"
        local f = io.open(tmp, "wb")                -- binary: LF stays LF on Windows
        if not f then return false end
        f:write(text)
        f:close()
        if Raw(path) == nil then
            if not os.rename(tmp, path) then return false end
            os.remove(path .. ".bak")
            return true
        end
        local bak = path .. ".bak"
        os.remove(bak)
        if not os.rename(path, bak) then os.remove(tmp); return false end
        if not os.rename(tmp, path) then os.rename(bak, path); return false end
        os.remove(bak)
        return true
    end

    -- values, text, order: key -> raw string value, as written ("40", "true")
    function C.ReadValues(path)
        local text = ReadText(path)
        if not text then return nil end
        local values, order = {}, {}
        for _, line in ipairs(Lines(text)) do
            local k, v = line:match("^[ \t\r\n]*([%w_]+)[ \t\r\n]*=[ \t\r\n]*(.-)[ \t\r\n]*$")
            if k then
                v = Trim((v:gsub("[ \t\r\n];.*$", "")))
                if values[k] == nil then order[#order + 1] = k; values[k] = v end
            end
        end
        return values, text, order
    end

    local function Bump()
        local n = Kit.Shared("MISERY_ConfigWrites")
        Kit.SetShared("MISERY_ConfigWrites", (type(n) == "number" and n or 0) + 1)
        -- ModdingFramework mods (Nexus) re-read at once when this engine function runs: they hook it as a doorbell
        pcall(function() Kit.KSL():IsUnattended() end)
    end
    C.Bump = Bump

    -- change one value in place; comments and order stay. Returns true when written.
    function C.WriteValue(path, key, value)
        local text = ReadText(path)
        if not text then return false end
        local out, done = {}, false
        for _, line in ipairs(Lines(text)) do
            local k = line:match("^[ \t\r\n]*([%w_]+)[ \t\r\n]*=")
            if k == key and not done then
                line = key .. "=" .. C.Format(value) .. (line:match("([ \t\r\n];.*)$") or "")
                done = true
            end
            out[#out + 1] = line
        end
        if not done then out[#out + 1] = key .. "=" .. C.Format(value) end
        if not C.WriteText(path, table.concat(out, "\n") .. "\n") then return false end
        Bump()
        return true
    end

    -- the menu's view of a config.ini: { title, desc, version, help = {key = text}, settings = {...} } or nil
    function C.Describe(path)
        local text = ReadText(path)
        if not text then return nil end
        local out = { settings = {}, help = {}, tr = {} }
        local pending, category
        for _, line in ipairs(Lines(text)) do
            local tag, rest = line:match("^[ \t\r\n]*;[ \t\r\n]*@(%w+)[ \t\r\n]*(.-)[ \t\r\n]*$")
            local k, v = line:match("^[ \t\r\n]*([%w_]+)[ \t\r\n]*=[ \t\r\n]*(.-)[ \t\r\n]*$")
            if tag == "title" then out.title = rest
            elseif tag == "desc" then out.desc = rest
            elseif tag == "version" then out.version = rest
            elseif tag == "author" then out.author = rest
            elseif tag == "help" then
                local hk, ht = rest:match("^([%w_]+)[ \t\r\n]+(.+)$")
                if hk then out.help[hk] = ht end
            elseif tag == "tr" then
                local l, what, more = rest:match("^(%a+)[ \t]+(%a+)[ \t]+(.+)$")
                if l then
                    local t = out.tr[l] or { label = {}, help = {}, category = {} }
                    out.tr[l] = t
                    if what == "title" or what == "desc" then t[what] = more
                    elseif what == "label" or what == "help" then
                        local key, text = more:match("^([%w_]+)[ \t]+(.+)$")
                        if key then t[what][key] = text end
                    elseif what == "category" then
                        local n, name = more:match("^(%d+)[ \t]+(.+)$")
                        if n then t.category[tonumber(n)] = name end
                    end
                end
            elseif tag == "category" then
                local n, name = rest:match("^(%d+)[ \t\r\n]+(.+)$")
                if n then category = { name = name, order = tonumber(n) } end
            elseif tag == "bool" then pending = { type = "bool", label = rest }
            elseif tag == "icon" then
                local icon, label = rest:match("^([^ \t\r\n]+)[ \t\r\n]+(.+)$")
                if icon then pending = { type = "bool", icon = icon, label = label } end
            elseif tag == "number" then
                local mn, mx, st, lb = rest:match("^([^ \t\r\n]+)[ \t\r\n]+([^ \t\r\n]+)[ \t\r\n]+([^ \t\r\n]+)[ \t\r\n]+(.+)$")
                if mn then pending = { type = "number", min = tonumber(mn), max = tonumber(mx), step = tonumber(st), label = lb } end
            elseif k then
                if pending then
                    if category then pending.category, pending.categoryOrder = category.name, category.order end
                    pending.key = k
                    pending.help = out.help[k]
                    pending.value = C.Convert(pending.type, Trim((v:gsub("[ \t\r\n];.*$", ""))), pending.type == "bool" and false or 0)
                    out.settings[#out.settings + 1] = pending
                end
                pending, category = nil, nil
            elseif not line:match("^[ \t\r\n]*;") then
                pending, category = nil, nil
            end
        end
        if #out.settings == 0 then return nil end
        return out
    end

    -- a Describe result in another language, where the file has "; @tr" lines for it: title, desc, labels, help,
    -- categories. Missing translations keep the plain text. Changes d in place and returns it.
    function C.Localize(d, lang)
        local t = d and d.tr and d.tr[lang]
        if not t then return d end
        d.title, d.desc = t.title or d.title, t.desc or d.desc
        for _, s in ipairs(d.settings) do
            s.label = t.label[s.key] or s.label
            s.help = t.help[s.key] or s.help
            if s.categoryOrder and t.category[s.categoryOrder] then s.category = t.category[s.categoryOrder] end
        end
        return d
    end

    -- settings split by category, in order; the uncategorised ones first
    function C.Groups(settings)
        local plain, byName, groups = { settings = {} }, {}, {}
        for _, s in ipairs(settings) do
            local g = plain
            if s.category then
                g = byName[s.category]
                if not g then
                    g = { category = s.category, order = s.categoryOrder or math.huge, settings = {} }
                    byName[s.category], groups[#groups + 1] = g, g
                end
            end
            g.settings[#g.settings + 1] = s
        end
        table.sort(groups, function(a, b)
            if a.order ~= b.order then return a.order < b.order end
            return a.category < b.category
        end)
        if #plain.settings > 0 or #groups == 0 then table.insert(groups, 1, plain) end
        return groups
    end

    -- put back the values from config.default.ini (all, or one key). Returns how many changed.
    function C.Reset(dir, key)
        local def = C.ReadValues(dir .. "/config.default.ini")
        local cur = C.ReadValues(dir .. "/config.ini")
        if not (def and cur) then return 0 end
        local n = 0
        for k, d in pairs(def) do
            if (key == nil or k == key) and cur[k] ~= nil and cur[k] ~= d and C.WriteValue(dir .. "/config.ini", k, d) then n = n + 1 end
        end
        return n
    end

    -- the settings list a mod declares, flattened: a { category = "Look" } entry puts the following ones in that group
    local function Flatten(list)
        local out, order, cur, n = {}, {}, nil, 0
        local function Walk(l)
            for _, s in ipairs(l) do
                if type(s) == "table" and s.key == nil and s.category and #s == 0 then cur = s.category
                elseif type(s) == "table" and s.key == nil then     -- { category = "Look", {key...}, {key...} }
                    local saved = cur
                    cur = s.category or cur
                    Walk(s)
                    cur = saved
                elseif type(s) == "table" then
                    local c = {}
                    for k, v in pairs(s) do c[k] = v end
                    c.category = s.category or cur
                    if type(c.category) == "table" then c.categoryTr, c.category = c.category, Plain(c.category) end
                    if c.category then
                        if not order[c.category] then n = n + 1; order[c.category] = n end
                        c.categoryOrder = order[c.category]
                    end
                    out[#out + 1] = c
                end
            end
        end
        Walk(list)
        return out
    end
    C.Flatten = Flatten

    local function OneLine(s) return (tostring(s):gsub("[\r\n]+", " "):gsub("[ \t\r\n]+", " ")) end

    local Obj = {}
    Obj.__index = Obj

    -- C.New{ dir, title, config, settings, description, version, author, onChange } -> settings object with :Poll()
    function C.New(o)
        local self = setmetatable({
            dir = o.dir, path = o.dir .. "/config.ini", title = Plain(o.title), titleTr = o.title, config = o.config,
            settings = Flatten(o.settings or {}), onChange = o.onChange, info = o,
            nextRead = 0, seen = nil, lastText = nil, defaults = {},
        }, Obj)
        local declared = {}
        for _, s in ipairs(self.settings) do
            s.labelTr, s.label = s.label, Plain(s.label)
            s.helpTr, s.help = s.help, Plain(s.help)
            declared[s.key] = true
            if s.type == nil then
                local t = type(self.config[s.key])
                s.type = t == "boolean" and "bool" or t
            end
        end
        -- plain keys of the config table that no setting shows are still saved, so hand edits work for them too
        self.extra = {}
        for k, v in pairs(self.config) do
            local t = type(v) == "boolean" and "bool" or type(v)
            if type(k) == "string" and not declared[k] and (t == "bool" or t == "number" or t == "string") then
                self.extra[#self.extra + 1] = { key = k, type = t }
            end
        end
        table.sort(self.extra, function(a, b) return a.key < b.key end)
        for _, s in ipairs(self.settings) do self.defaults[s.key] = self.config[s.key] end
        for _, s in ipairs(self.extra) do self.defaults[s.key] = self.config[s.key] end
        self:Ensure()
        self:SaveDefaults()
        self:Read(true)
        return self
    end

    -- write config.ini from the declared settings: labels and limits follow the mod's current version,
    -- the player's values stay. Written only when the text changes.
    function Obj:Ensure()
        local values, text = C.ReadValues(self.path)
        values = values or {}
        local info, L = self.info, {}
        L[#L + 1] = "; @title " .. OneLine(self.title)
        if info.description then L[#L + 1] = "; @desc " .. OneLine(Plain(info.description)) end
        if info.version then L[#L + 1] = "; @version " .. OneLine(info.version) end
        if info.author then L[#L + 1] = "; @author " .. OneLine(info.author) end
        for _, s in ipairs(self.settings) do
            if s.help then L[#L + 1] = "; @help " .. s.key .. " " .. OneLine(s.help) end
        end
        local function Tr(lang, line) L[#L + 1] = "; @tr " .. lang .. " " .. line end
        Others(self.titleTr, function(l, t) Tr(l, "title " .. OneLine(t)) end)
        Others(info.description, function(l, t) Tr(l, "desc " .. OneLine(t)) end)
        local catDone = {}
        for _, s in ipairs(self.settings) do
            Others(s.labelTr, function(l, t) Tr(l, "label " .. s.key .. " " .. OneLine(t)) end)
            Others(s.helpTr, function(l, t) Tr(l, "help " .. s.key .. " " .. OneLine(t)) end)
            if s.categoryTr and not catDone[s.categoryOrder] then
                catDone[s.categoryOrder] = true
                Others(s.categoryTr, function(l, t) Tr(l, "category " .. s.categoryOrder .. " " .. OneLine(t)) end)
            end
        end
        L[#L + 1] = "; Settings of " .. OneLine(self.title) .. ". Change them in game (mods menu, F9) or in the launcher."
        local function Value(s)
            local v = values[s.key]
            if v == nil then return C.Format(self.config[s.key]) end
            return v
        end
        for _, s in ipairs(self.settings) do
            if s.category then L[#L + 1] = string.format("; @category %d %s", s.categoryOrder, OneLine(s.category)) end
            local label = OneLine(s.label or s.key)
            if s.type == "bool" and s.icon then L[#L + 1] = "; @icon " .. s.icon .. " " .. label
            elseif s.type == "bool" then L[#L + 1] = "; @bool " .. label
            elseif s.type == "number" then
                L[#L + 1] = string.format("; @number %s %s %s %s", C.Format(s.min or 0), C.Format(s.max or 100), C.Format(s.step or 1), label)
            else L[#L + 1] = "; " .. label end
            L[#L + 1] = s.key .. "=" .. Value(s)
        end
        if #self.extra > 0 then
            L[#L + 1] = "; Not in the menu:"
            for _, s in ipairs(self.extra) do L[#L + 1] = s.key .. "=" .. Value(s) end
        end
        local new = table.concat(L, "\n") .. "\n"
        if text and new == text:gsub("\r", "") then return end
        C.WriteText(self.path, new)
    end

    -- config.default.ini: the mod's own defaults, for "reset" in the menu and the launcher
    function Obj:SaveDefaults()
        local L = { "; Defaults of " .. OneLine(self.title) .. ", written by the mod on load. Do not edit." }
        for _, s in ipairs(self.settings) do L[#L + 1] = s.key .. "=" .. C.Format(self.defaults[s.key]) end
        local text = table.concat(L, "\n") .. "\n"
        local path = self.dir .. "/config.default.ini"
        if ReadText(path) ~= text then C.WriteText(path, text) end
    end

    function Obj:Read(first)
        local values, text = C.ReadValues(self.path)
        if not values or text == self.lastText then return end
        self.lastText = text
        local all = {}
        for _, s in ipairs(self.settings) do all[#all + 1] = s end
        for _, s in ipairs(self.extra) do all[#all + 1] = s end
        for _, s in ipairs(all) do
            if values[s.key] == nil and not first then goto next end   -- missing from a half-written file: keep
            local old = self.config[s.key]
            local new = C.Convert(s.type, values[s.key], self.defaults[s.key])
            if s.type == "number" and type(new) == "number" then
                if s.min then new = math.max(s.min, new) end
                if s.max then new = math.min(s.max, new) end
            end
            if new ~= old then
                self.config[s.key] = new
                if not first and self.onChange then pcall(self.onChange, s.key, new, old) end
            end
            ::next::
        end
    end

    function Obj:Poll()
        local w = Kit.Shared("MISERY_ConfigWrites")
        local now = os.clock()
        if w ~= self.seen then self.seen, self.nextRead = w, 0 end
        if now < self.nextRead then return end
        self.nextRead = now + C.POLL_SECONDS
        self:Read(false)
    end

    function Obj:Set(key, value)
        if not C.WriteValue(self.path, key, value) then return false end
        self.nextRead = 0
        return true
    end
    function Obj:Get(key) return self.config[key] end
    function Obj:Reset(key)
        local n = C.Reset(self.dir, key)
        self.nextRead = 0
        return n
    end
end
