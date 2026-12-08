-- Keys. M:OnKey("F9", fn) or M:OnKey("F9", fn, { ctrl = true }).
-- The key callback from UE4SS only sets a flag; fn runs in the mod's next tick like any step, guarded and timed.
-- The key may also name a setting: M:OnKey({ setting = "MenuKey", default = "F9" }, fn) reads config[MenuKey] at load.
return function(Kit)
    local Input = {}
    Input.__index = Input

    function Input:Poll()
        for _, b in ipairs(self.binds) do
            if b.pressed > 0 then
                b.pressed = 0
                local ok, err = self.mod:Run("key " .. b.key, b.fn)
                if not ok then self.mod.Log("key " .. b.key .. " error: " .. tostring(err)) end
            end
        end
    end

    function Kit.ModClass:OnKey(key, fn, mods)
        if type(key) == "table" then
            local cfg = self.opts.config or {}
            key = tostring(cfg[key.setting] or key.default or "")
        end
        key = key:upper()
        if not (Key and Key[key]) then
            self.Log("unknown key '" .. key .. "', not bound")
            return false
        end
        self.input = self.input or setmetatable({ mod = self, binds = {} }, Input)
        local b = { key = key, fn = fn, pressed = 0 }
        self.input.binds[#self.input.binds + 1] = b
        local list = {}
        if mods and mods.ctrl then list[#list + 1] = ModifierKey.CONTROL end
        if mods and mods.shift then list[#list + 1] = ModifierKey.SHIFT end
        if mods and mods.alt then list[#list + 1] = ModifierKey.ALT end
        local ok = pcall(function()
            if #list > 0 then RegisterKeyBind(Key[key], list, function() b.pressed = b.pressed + 1 end)
            else RegisterKeyBind(Key[key], function() b.pressed = b.pressed + 1 end) end
        end)
        if not ok then self.Log("could not bind key " .. key) end
        return ok
    end
end
