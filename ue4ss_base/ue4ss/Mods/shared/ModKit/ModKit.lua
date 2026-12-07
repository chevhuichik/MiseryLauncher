local here = ((debug.getinfo(1, "S").source or ""):gsub("^@", ""):gsub("\\", "/"))
local mods = here:match("^(.*)/shared/ModKit/ModKit%.lua$") or "ue4ss/Mods"
local lib = mods .. "/ModdingFramework/lib/"
local real = lib .. "ModKit/ModKit.lua"

local f = io.open(real, "r")
if not f then
    error("module 'ModKit' not found: no " .. real, 0)
end
f:close()

package.path = lib .. "?/?.lua;" .. lib .. "?.lua;" .. package.path
local chunk, err = loadfile(real)
if not chunk then error(err, 0) end
return chunk("ModKit", real)
