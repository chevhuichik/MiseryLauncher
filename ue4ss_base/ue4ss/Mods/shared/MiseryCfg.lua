-- Settings for our own mods through the framework's ModConfigLib: the "МОДЫ" panel (MiseryMenu) and the launcher, saved to
-- <mod>/config.ini. Without the framework the mod keeps its defaults. Call :Poll() from the mod's loop to apply changes live.
-- info = { description = "...", version = "..." } (optional) is kept in the file's header as "; @desc ..." and
-- "; @version ..." lines for the panel; ModConfigLib and the launcher skip comment lines they do not know.
local function Header(path, info)
    local f = io.open(path, "r")
    if not f then return end
    local old = f:read("a"):gsub("\r", "")
    f:close()
    local lines, at = {}, 0
    for line in (old .. "\n"):gmatch("(.-)\n") do
        if not (line:match("^%s*;%s*@desc%s") or line:match("^%s*;%s*@version%s")) then
            lines[#lines + 1] = line
            if line:match("^%s*;%s*@title") then at = #lines end
        end
    end
    while lines[#lines] == "" do table.remove(lines) end
    local function Put(tag, v)
        if v == nil or tostring(v) == "" then return end
        at = at + 1
        table.insert(lines, at, "; @" .. tag .. " " .. tostring(v):gsub("%s+", " "))
    end
    Put("desc", info.description)
    Put("version", info.version)
    local text = table.concat(lines, "\n") .. "\n"
    if text == old then return end
    local tmp = path .. ".tmp"
    f = io.open(tmp, "w")
    if not f then return end
    f:write(text)
    f:close()
    local bak = path .. ".bak"
    os.remove(bak)
    if not os.rename(path, bak) then os.remove(tmp) return end
    if not os.rename(tmp, path) then os.rename(bak, path) return end
    os.remove(bak)
end

return function(mod, title, config, settings, info)
    local lib = "ue4ss/Mods/ModdingFramework/lib/"
    if not package.path:find(lib, 1, true) then package.path = lib .. "?/?.lua;" .. lib .. "?.lua;" .. package.path end
    local ok, Lib = pcall(require, "ModConfigLib")
    local s = ok and type(Lib) == "table" and select(2, pcall(Lib.New, { dir = "ue4ss/Mods/" .. mod, title = title, config = config, settings = settings }))
    if type(s) ~= "table" then
        print("[" .. mod .. "] config off (no ModConfigLib), defaults used\n")
        return { Poll = function() end }
    end
    if type(info) == "table" and (info.description or info.version) then pcall(Header, "ue4ss/Mods/" .. mod .. "/config.ini", info) end
    return s
end
