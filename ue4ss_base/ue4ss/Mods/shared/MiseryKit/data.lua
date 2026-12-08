-- Small persistent data for a mod: Mods/<mod>/data_<name>.txt, one "key=value" per line, written atomically.
--   local seen = M:Data("seen")          -- loads the file now (empty if missing)
--   seen:Set("bunker_east", true)        -- strings, numbers and booleans
--   if seen:Get("bunker_east") then ... end
--   seen:Save()                          -- writes only when something changed; also saved on world change
-- Keep it small (hundreds of keys, not millions): the whole file is rewritten on each save.
return function(Kit)
    local Store = {}
    Store.__index = Store

    local function Encode(v)
        if type(v) == "string" then return "s:" .. v:gsub("\\", "\\\\"):gsub("\n", "\\n"):gsub("\r", "\\r") end
        if type(v) == "boolean" then return v and "b:1" or "b:0" end
        return "n:" .. Kit.Config.Format(v)
    end
    local function Decode(s)
        local t, v = s:match("^(%a):(.*)$")
        if t == "b" then return v == "1" end
        if t == "n" then return tonumber(v) end
        if t == "s" then
            return (v:gsub("\\(.)", function(c) return c == "n" and "\n" or c == "r" and "\r" or c end))
        end
        return s
    end

    function Store:Get(k, default)
        local v = self.values[k]
        if v == nil then return default end
        return v
    end
    function Store:Set(k, v)
        assert(type(k) == "string" and k:match("^[^=\n]+$"), "data key must be a string without '=' or newlines")
        assert(v == nil or type(v) == "string" or type(v) == "number" or type(v) == "boolean", "data value: string, number or boolean")
        if self.values[k] ~= v then self.values[k] = v; self.dirty = true end
    end
    function Store:Keys()
        local out = {}
        for k in pairs(self.values) do out[#out + 1] = k end
        table.sort(out)
        return out
    end
    function Store:Save()
        if not self.dirty then return true end
        local L = {}
        for _, k in ipairs(self:Keys()) do L[#L + 1] = k .. "=" .. Encode(self.values[k]) end
        local ok = Kit.Config.WriteText(self.path, table.concat(L, "\n") .. "\n")
        if ok then self.dirty = false end
        return ok
    end

    function Kit.ModClass:Data(name)
        self.stores = self.stores or {}
        if self.stores[name] then return self.stores[name] end
        assert(type(name) == "string" and name:match("^[%w_%-]+$"), "M:Data(name): letters, digits, _ and - only")
        local s = setmetatable({ path = self.Dir .. "/data_" .. name .. ".txt", values = {}, dirty = false }, Store)
        local text = Kit.Config.ReadText(s.path)
        for line in ((text or ""):gsub("\r", "") .. "\n"):gmatch("(.-)\n") do
            local k, v = line:match("^([^=]+)=(.*)$")
            if k then s.values[k] = Decode(v) end
        end
        self.stores[name] = s
        if not self.savesOnWorld then
            self.savesOnWorld = true
            self:OnWorld(function() for _, st in pairs(self.stores) do st:Save() end end)
        end
        return s
    end
end
