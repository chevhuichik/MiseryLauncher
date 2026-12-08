-- MiseryKit 2: a small, safe runtime for MISERY UE4SS Lua mods.
--
--   local Kit = require("MiseryKit")
--   local C = { Enabled = true, Strength = 50 }
--   local M = Kit.Mod("MyMod", {
--       title = "My mod", description = "What it does in one line", version = "1.0", needs = 200,
--       config = C,
--       settings = {
--           { key = "Enabled", type = "bool", label = "Enabled" },
--           { key = "Strength", type = "number", min = 0, max = 100, step = 5, label = "Strength" },
--       },
--   })
--   M:Every(0.1, "update", function(now) if C.Enabled then ... end end)
--
-- Docs: https://github.com/chevhuichik/MiseryKit
-- Files: this one loads shared/MiseryKit/*.lua. Each mod has its own Lua state, so each mod gets its own copy.
local Kit = require("MiseryKit.core")
for _, part in ipairs({ "find", "config", "game", "net", "data", "input" }) do
    local ok, install = pcall(require, "MiseryKit." .. part)
    if ok and type(install) == "function" then
        install(Kit)
    else
        print("[MiseryKit] missing or broken part '" .. part .. "' (" .. tostring(install) .. "): reinstall MiseryKit\n")
    end
end
return Kit
