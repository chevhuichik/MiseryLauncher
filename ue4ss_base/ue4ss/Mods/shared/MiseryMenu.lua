-- MiseryMenu: the "МОДЫ" panel (replaces the Nexus ModConfig mod). One host mod owns it (Mods/MiseryMenu), because every
-- UE4SS mod has its own Lua state.
--   main menu: button "МОДЫ" bottom right (above FEEDBACK) -> panel over the whole screen
--   in game:   F10 or Esc > "МОДЫ" -> panel on the left 35 %, the world stays visible and live for previewing
-- It lists every mod folder (Scripts/main.lua or an annotated config.ini): on/off switch (mods.txt + enabled.txt, the
-- same way the launcher does it; applies after a restart), title, "; @desc", "; @version" and all settings. Values go
-- to the same config.ini through ModConfigLib.WriteValue, which bumps MISERY_ConfigWrites, so each mod's Settings:Poll()
-- applies them live. Reset buttons copy values back from config.default.ini.
-- Safety: no UObject is kept between ticks. Only strings are stored (the root widget's path, button names, row
-- numbers); widgets are found again from the root each time. Every clickable is a clone of the game's BP_MenuButton, so
-- one hook on its click event is enough: the hook only queues the button's name and a Kit step does the work.
local Kit = require("MiseryKit")
local V = Kit.V

local LIBDIR = "ue4ss/Mods/ModdingFramework/lib/"
if not package.path:find(LIBDIR, 1, true) then package.path = LIBDIR .. "?/?.lua;" .. LIBDIR .. "?.lua;" .. package.path end
local okLib, Lib = pcall(require, "ModConfigLib")
if not (okLib and type(Lib) == "table") then Lib = nil end

local Menu = { Dir = "ue4ss/Mods", Lang = "ru", startOn = {} }
-- never switchable from the panel: the panel itself and what everything else needs
Menu.PROTECTED = { MiseryMenu = true, ModdingFramework = true, BPModLoaderMod = true, BPML_GenericFunctions = true, shared = true }

local TEXT = {
    ru = { button = "МОДЫ", title = "МОДЫ", close = "ЗАКРЫТЬ", back = "< НАЗАД", on = "ВКЛ", off = "ВЫКЛ",
        hint = "Модов: %d. F10 открывает и закрывает это окно.", restart = "применится после перезапуска игры",
        resetAll = "СБРОСИТЬ НАСТРОЙКИ ВСЕХ МОДОВ", resetMod = "СБРОСИТЬ НАСТРОЙКИ МОДА", sure = "ТОЧНО СБРОСИТЬ? НАЖМИ ЕЩЁ РАЗ",
        version = "версия %s", folder = "папка %s", enabled = "Мод включён", system = "системный",
        noSettings = "У этого мода нет настроек.", noLib = "Нет ModdingFramework: настройки недоступны, только включение модов." },
    en = { button = "MODS", title = "MODS", close = "CLOSE", back = "< BACK", on = "ON", off = "OFF",
        hint = "Mods: %d. F10 opens and closes this window.", restart = "applies after the game restarts",
        resetAll = "RESET SETTINGS OF ALL MODS", resetMod = "RESET THIS MOD'S SETTINGS", sure = "REALLY RESET? CLICK AGAIN",
        version = "version %s", folder = "folder %s", enabled = "Mod enabled", system = "system",
        noSettings = "This mod has no settings.", noLib = "No ModdingFramework: settings are off, only mod switches work." },
}
local function T(key, ...)
    local s = (TEXT[Menu.Lang] or TEXT.en)[key] or TEXT.en[key] or key
    return select("#", ...) > 0 and string.format(s, ...) or s
end
Menu.T = T

-- ---------------------------------------------------------------- files (no engine calls except the folder list)
local function ReadFile(path)
    local f = io.open(path, "r")
    if not f then return nil end
    local text = f:read("a")
    f:close()
    return (text:gsub("\r", ""))
end
local function Exists(path)
    local f = io.open(path, "r")
    if f then f:close() end
    return f ~= nil
end
-- write through a temp file; the old file stays as <path><bakExt>
local function Replace(path, text, bakExt)
    local tmp, bak = path .. ".tmp", path .. bakExt
    local f = io.open(tmp, "w")
    if not f then return false end
    f:write(text)
    f:close()
    os.remove(bak)
    if Exists(path) and not os.rename(path, bak) then os.remove(tmp) return false end
    if not os.rename(tmp, path) then os.rename(bak, path) return false end
    return true
end

local function Child(node, name)
    if type(node) ~= "table" and type(node) ~= "userdata" then return nil end
    if node[name] ~= nil then return node[name] end
    for k, v in pairs(node) do
        if type(k) == "string" and k:lower() == name:lower() then return v end
    end
end
local function Folders()
    local names = {}
    pcall(function()
        local node = IterateGameDirectories().Game
        for _, part in ipairs({ "Binaries", "Win64", "ue4ss", "Mods" }) do node = Child(node, part) end
        for name, sub in pairs(node) do
            if type(name) == "string" and not name:find("^__") and type(sub) ~= "string" then names[#names + 1] = name end
        end
    end)
    table.sort(names, function(a, b) return a:lower() < b:lower() end)
    return names
end
Menu.Folders = Folders

local MODLINE = "^%s*([^;:%s][^:]-)%s*:%s*([01])%s*$"
function Menu.ModsTxt()
    local state = {}
    for line in ((ReadFile(Menu.Dir .. "/mods.txt") or "") .. "\n"):gmatch("(.-)\n") do
        local name, n = line:match(MODLINE)
        if name and state[name] == nil then state[name] = n == "1" end
    end
    return state
end

-- same as the launcher's /api/toggle: the "Name : n" line in mods.txt, and enabled.txt <-> enabled.txt.off (UE4SS
-- loads a mod with enabled.txt whatever mods.txt says). Other lines, their order and comments are left alone.
function Menu.SetEnabled(name, on)
    if Menu.PROTECTED[name] or type(name) ~= "string" or name == "" then return false end
    local path = Menu.Dir .. "/mods.txt"
    local lines, done = {}, false
    for line in ((ReadFile(path) or "") .. "\n"):gmatch("(.-)\n") do
        if line:match(MODLINE) == name then               -- every line of that name, should it be listed twice
            line = line:gsub("[01](%s*)$", (on and "1" or "0") .. "%1")
            done = true
        end
        lines[#lines + 1] = line
    end
    while lines[#lines] == "" do table.remove(lines) end
    if not done then lines[#lines + 1] = name .. " : " .. (on and "1" or "0") end
    if not Replace(path, table.concat(lines, "\n") .. "\n", ".menu_bak") then return false end
    local et = Menu.Dir .. "/" .. name .. "/enabled.txt"
    if not on and Exists(et) then os.remove(et .. ".off"); os.rename(et, et .. ".off") end
    if on and Exists(et .. ".off") then os.rename(et .. ".off", et) end
    return true
end

function Menu.Discover()
    local state, list = Menu.ModsTxt(), {}
    for _, name in ipairs(Folders()) do
        local dir = Menu.Dir .. "/" .. name
        local cfg = dir .. "/config.ini"
        local okD, d = pcall(function() return Lib and Lib.Describe(cfg) end)
        if not (okD and type(d) == "table") then d = nil end
        local script = Exists(dir .. "/Scripts/main.lua")
        if (d or script) and name ~= "shared" then
            local text = "\n" .. (d and ReadFile(cfg) or "")
            local m = { name = name, dir = dir, path = d and cfg or nil, settings = d and d.settings or {}, script = script,
                title = d and d.title or name, protected = Menu.PROTECTED[name] == true,
                desc = text:match("\n%s*;%s*@desc%s+([^\n]+)"), version = text:match("\n%s*;%s*@version%s+([^\n]+)") }
            m.on = state[name] == true or Exists(dir .. "/enabled.txt")
            if Menu.startOn[name] == nil then Menu.startOn[name] = m.on end     -- what this game session started with
            m.changed = m.on ~= Menu.startOn[name]
            m.hasDefaults = #m.settings > 0 and Exists(dir .. "/config.default.ini")
            list[#list + 1] = m
        end
    end
    table.sort(list, function(a, b) return a.title < b.title end)
    return list
end

function Menu.Write(mod, s, value)
    if not (Lib and mod.path and Lib.WriteValue(mod.path, s.key, value)) then return false end
    s.value = value
    return true
end

-- values back from config.default.ini (written by ModConfigLib when the mod loads); returns how many changed
function Menu.Reset(mod)
    if not (Lib and mod.path) then return 0 end
    local def = Lib.ReadValues(mod.dir .. "/config.default.ini")
    local cur = Lib.ReadValues(mod.path)
    if not (def and cur) then return 0 end
    local n = 0
    for _, s in ipairs(mod.settings) do
        local d = def[s.key]
        if d ~= nil and d ~= cur[s.key] and Lib.WriteValue(mod.path, s.key, d) then n = n + 1 end
    end
    return n
end
function Menu.ResetAll()
    local n = 0
    for _, mod in ipairs(Menu.Discover()) do n = n + Menu.Reset(mod) end
    return n
end

-- one click on - / +, or a typed number: on the step grid, inside min..max
function Menu.Clamp(s, v)
    if s.step and s.step > 0 then
        local base = s.min or 0
        v = base + math.floor((v - base) / s.step + 0.5) * s.step
    end
    if s.min then v = math.max(s.min, v) end
    if s.max then v = math.min(s.max, v) end
    return tonumber(string.format("%.4f", v))
end

-- ---------------------------------------------------------------- UI
local WP = "/Game/SurvivalGameKitV2/Blueprints/Widgets/"
local BUTTON = WP .. "BP_MenuButton.BP_MenuButton_C"
local CLICK = BUTTON .. ":BndEvt__RootButton_K2Node_ComponentBoundEvent_0_OnButtonClickedEvent__DelegateSignature"
local MAIN_CONSTRUCT = WP .. "BP_MainMenu.BP_MainMenu_C:Construct"
local TOGGLE_ESC = "/Game/SurvivalGameKitV2/Blueprints/Characters/BP_SGKController.BP_SGKController_C:ToggleInGameMenu"
local PLATE = "/Game/Textures/GUI/IngameMenu/T_IngameMenu_4.T_IngameMenu_4"
local TITLE_FONT = "/Game/Blueprints/ThirdPerson/Widgets/Fonts/Capture_it_Font.Capture_it_Font"
local FILL = { SizeRule = 1, Value = 1 }
local WHITE, DIM, AMBER = { R = 0.86, G = 0.84, B = 0.78, A = 1 }, { R = 0.6, G = 0.58, B = 0.54, A = 1 }, { R = 0.95, G = 0.62, B = 0.2, A = 1 }
local GAME_WIDTH = 0.35
local OPEN = "@open"

local M, Log
local S
local scanned = false      -- survives level changes: once the Construct hook is bound nothing has to be looked for
local menuSeen = false     -- the title menu was built and no HUD has been seen since
local scans = 0
local function Fresh()
    S = { open = false, actions = {}, fields = {}, queue = {}, collapsed = S and S.collapsed or {},
        view = "list", scanAt = 0, pauseTries = 0, seq = 0 }
end
Fresh()
Menu.State = function() return S end

local function Cls(name) return Kit.Static("/Script/UMG." .. name) end
local function WBL() return Kit.Static("/Script/UMG.Default__WidgetBlueprintLibrary") end
local function New(ctx, cls)
    S.seq = S.seq + 1
    return StaticConstructObject(Cls(cls), ctx.tree, FName(string.format("MiseryMenu_%s_%d_%d", cls, ctx.id, S.seq)))
end
local function ClassName(w) return w:GetClass():GetFName():ToString() end

local function SetBtnText(b, text)
    b.ButtonText = FText(text)
    pcall(function() b.Text:SetText(FText(text)) end)
end
-- a clone of the game's menu button in a SizeBox; its name -> action is all we remember of it
local function Button(ctx, text, action, width, height)
    local b = WBL():Create(ctx.pc, ctx.btnClass, ctx.pc)
    SetBtnText(b, text)
    if not ctx.font then pcall(function() ctx.font = b.TextFont end) end
    S.actions[b:GetFullName()] = action
    local box = New(ctx, "SizeBox")
    box:SetHeightOverride(height or 38)
    if width then box:SetWidthOverride(width) end
    box:SetContent(b)
    return box
end
local function Text(ctx, str, size, color, wrap)
    local t = New(ctx, "TextBlock")
    if ctx.font then pcall(function() t:SetFont(ctx.font) end) end
    pcall(function() local f = t.Font; f.Size = size or 14; t:SetFont(f) end)
    pcall(function() t:SetColorAndOpacity({ SpecifiedColor = color or WHITE, ColorUseRule = 0 }) end)
    pcall(function() t:SetShadowOffset({ X = 1, Y = 1 }); t:SetShadowColorAndOpacity({ R = 0, G = 0, B = 0, A = 0.8 }) end)
    if wrap ~= false then pcall(function() t:SetAutoWrapText(true) end) end
    t:SetText(FText(str))
    return t
end
local function HBox(ctx, ...)
    local hb = New(ctx, "HorizontalBox")
    for i, w in ipairs({ ...}) do
        local slot = hb:AddChildToHorizontalBox(w)
        pcall(function()
            if i == 1 then slot:SetSize(FILL) end                         -- the first child (label) takes the free room
            slot:SetVerticalAlignment(2)
            slot:SetPadding({ Left = i == 1 and 0 or 6, Top = 0, Right = 0, Bottom = 0 })
        end)
    end
    return hb
end

-- root -> column -> [1] scroll box; found again on every use
local function Root()
    if not S.rootPath then return nil end
    local r = Kit.Find(S.rootPath)
    if V(r) then return r end
    S.open, S.rootPath, S.actions, S.fields = false, nil, {}, {}        -- gone (level change): drop the path at once
    return nil
end
local function Scroll()
    local r = Root()
    local s = r and r:GetContent():GetChildAt(1)
    return V(s) and s or nil
end
local function RowAt(i)
    local s = Scroll()
    local row = s and s:GetChildAt(i)
    return V(row) and row or nil
end
local function LastOf(row) return row:GetChildAt(row:GetChildrenCount() - 1):GetContent() end   -- the button in the last SizeBox
local function FieldOf(row) return row:GetChildAt(2):GetContent() end                            -- label, -, [field], +

local function FindMod(name)
    for _, m in ipairs(S.mods or {}) do if m.name == name then return m end end
end

local function Fill(ctx, scroll)
    for k, a in pairs(S.actions) do if not a.keep then S.actions[k] = nil end end
    S.fields = {}
    scroll:ClearChildren()
    local n = 0
    local function Row(w)
        local slot = scroll:AddChild(w)
        pcall(function() slot:SetPadding({ Left = 0, Top = 3, Right = 8, Bottom = 3 }) end)
        n = n + 1
        return n - 1
    end
    local function Switch(mod)
        if mod.protected or not mod.script then return Text(ctx, mod.protected and T("system") or "", 11, DIM, false) end
        return Button(ctx, mod.on and T("on") or T("off"), { k = "enable", mod = mod.name }, 90)
    end
    local mod = S.view == "mod" and FindMod(S.modName)
    if not mod then
        S.view = "list"
        Row(Text(ctx, T("hint", #S.mods), 12, DIM))
        if not Lib then Row(Text(ctx, T("noLib"), 12, AMBER)) end
        for _, m in ipairs(S.mods) do
            local title = m.title .. (m.version and ("   v" .. m.version) or "")
            Row(HBox(ctx, Button(ctx, title, { k = "view", mod = m.name }), Switch(m)))
            if m.changed then Row(Text(ctx, T("restart"), 11, AMBER)) end
        end
        Row(Button(ctx, S.confirm == "all" and T("sure") or T("resetAll"), { k = "resetall" }))
        return
    end
    Row(Button(ctx, T("back"), { k = "back" }, 160))
    Row(Text(ctx, mod.title, 20))
    Row(Text(ctx, (mod.version and (T("version", mod.version) .. "   ") or "") .. T("folder", mod.name), 11, DIM))
    if mod.desc then Row(Text(ctx, mod.desc, 13)) end
    Row(HBox(ctx, Text(ctx, T("enabled"), 14), Switch(mod)))
    if mod.changed then Row(Text(ctx, T("restart"), 11, AMBER)) end
    if #mod.settings == 0 then Row(Text(ctx, T("noSettings"), 12, DIM)) return end
    if mod.hasDefaults then Row(Button(ctx, S.confirm == "mod" and T("sure") or T("resetMod"), { k = "reset" })) end
    for _, g in ipairs(Lib.Groups(mod.settings)) do
        local folded = false
        if g.category then
            local key = mod.name .. "|" .. g.category
            if S.collapsed[key] == nil then S.collapsed[key] = true end           -- categories start folded, as in ModConfig
            folded = S.collapsed[key]
            local label = (folded and "+  " or "-  ") .. g.category .. (folded and string.format("  (%d)", #g.settings) or "")
            Row(Button(ctx, label, { k = "fold", cat = key }))
        end
        for _, s in ipairs(folded and {} or g.settings) do
            local label = Text(ctx, s.label ~= "" and s.label or s.key, 13)
            if s.type == "bool" then
                local row = HBox(ctx, label)
                if s.icon then                                                  -- "; @icon file label": picture from the mod folder
                    pcall(function()
                        local img, box = New(ctx, "Image"), New(ctx, "SizeBox")
                        box:SetWidthOverride(30); box:SetHeightOverride(30); box:SetContent(img)
                        local tex = Kit.Static("/Script/Engine.Default__KismetRenderingLibrary"):ImportFileAsTexture2D(ctx.pc, mod.dir .. "/" .. s.icon)
                        if V(tex) then img:SetBrushFromTexture(tex, false) end
                        row:AddChildToHorizontalBox(box):SetVerticalAlignment(2)
                    end)
                end
                local a = { k = "bool", s = s }
                local slot = row:AddChildToHorizontalBox(Button(ctx, s.value and T("on") or T("off"), a, 90))
                pcall(function() slot:SetVerticalAlignment(2); slot:SetPadding({ Left = 6, Top = 0, Right = 0, Bottom = 0 }) end)
                a.row = Row(row)
            else
                local down, up = { k = "step", s = s, d = -1 }, { k = "step", s = s, d = 1 }
                local field, box = New(ctx, "EditableText"), New(ctx, "SizeBox")
                if ctx.font then pcall(function() field:SetFont(ctx.font) end) end
                pcall(function() local f = field.Font; f.Size = 13; field:SetFont(f) end)
                pcall(function() field.SelectAllTextWhenFocused = true; field.ClearKeyboardFocusOnCommit = true; field.RevertTextOnEscape = true end)
                pcall(function() field:SetJustification(1) end)
                field:SetText(FText(Lib.Format(s.value)))
                box:SetWidthOverride(84); box:SetContent(field)
                local row = Row(HBox(ctx, label, Button(ctx, "-", down, 34), box, Button(ctx, "+", up, 34)))
                down.row, up.row = row, row
                S.fields[#S.fields + 1] = { row = row, s = s, typing = false }
            end
        end
    end
end

local function Refill(keepScroll)
    local scroll = Scroll()
    if not scroll then return end
    local pc = Kit.PC()
    if not pc then return end
    local off
    if keepScroll then pcall(function() off = scroll:GetScrollOffset() end) end
    local ctx = { pc = pc, tree = scroll:GetOuter(), btnClass = Kit.Asset(BUTTON), id = math.random(100000000, 999999999) }
    if not ctx.btnClass then return end
    Fill(ctx, scroll)
    if off then pcall(function() scroll:SetScrollOffset(off) end) end
end

-- where the panel goes: the HUD canvas in game (proven by StatusBar), the main menu's own canvas on the title screen
local function Host(pc)
    local canvas, tree
    pcall(function()
        local hud = pc.PlayerHUD
        if V(hud) and V(hud.HUDCanvasPanel) then canvas, tree = hud.HUDCanvasPanel, hud.WidgetTree end
    end)
    if canvas then menuSeen = false return canvas, tree, "game" end
    if not menuSeen then return nil end                               -- no lookup that can miss: the title menu was seen
    pcall(function()
        local mm = FindFirstOf("BP_MainMenu_C")
        if V(mm) then canvas, tree = mm.BP_FeedbackButton:GetParent(), mm.WidgetTree end
    end)
    if V(canvas) then return canvas, tree, "menu" end
end

local function Open()
    if S.open and Root() then return true end
    local pc = Kit.PC()
    if not pc then return false end
    local canvas, tree, mode = Host(pc)
    local btnClass = Kit.Asset(BUTTON)
    if not (canvas and V(tree) and btnClass) then Log("cannot open: no HUD or main menu yet") return false end
    S.mods = Menu.Discover()
    local ctx = { pc = pc, tree = tree, btnClass = btnClass, id = math.random(100000000, 999999999) }
    local root = New(ctx, "Border")
    S.actions, S.fields, S.confirm = {}, {}, nil
    local ok, err = pcall(function()
        local plate = Kit.Asset(PLATE)                                  -- the game's riveted menu plate, 9-sliced
        if plate then
            root:SetBrushFromTexture(plate)
            pcall(function()
                local b, m = root.Background, root.Background.Margin
                b.DrawAs = 1
                m.Left, m.Top, m.Right, m.Bottom = 0.25, 0.25, 0.25, 0.25
            end)
            root:SetBrushColor({ R = 0.5, G = 0.5, B = 0.5, A = 0.97 })
        else
            root:SetBrushColor({ R = 0.02, G = 0.02, B = 0.02, A = 0.9 })
        end
        root:SetPadding({ Left = 30, Top = 26, Right = 22, Bottom = 26 })
        local col = New(ctx, "VerticalBox")
        root:SetContent(col)
        local close = Button(ctx, T("close"), { k = "close", keep = true }, 150)
        local title = Text(ctx, T("title"), 26, WHITE, false)
        pcall(function() local f = title.Font; local font = Kit.Asset(TITLE_FONT); if font then f.FontObject = font; title:SetFont(f) end end)
        col:AddChildToVerticalBox(HBox(ctx, title, close))
        local scroll = New(ctx, "ScrollBox")
        local slot = col:AddChildToVerticalBox(scroll)
        slot:SetSize(FILL)
        pcall(function() slot:SetPadding({ Left = 0, Top = 10, Right = 0, Bottom = 0 }) end)
        Fill(ctx, scroll)
        local cs = canvas:AddChildToCanvas(root)
        cs:SetAnchors({ Minimum = { X = 0, Y = 0 }, Maximum = { X = mode == "game" and GAME_WIDTH or 1, Y = 1 } })
        cs:SetOffsets({ Left = 0, Top = 0, Right = 0, Bottom = 0 })
        cs:SetZOrder(200)
    end)
    if not ok then
        Log("could not build the panel: " .. tostring(err))
        pcall(function() root:RemoveFromParent() end)
        S.actions, S.fields = {}, {}
        return false
    end
    S.open, S.mode, S.rootPath, S.pollAt, S.setInput = true, mode, Kit.PathOf(root), 0, false
    -- input only after the panel exists, and only in game with the cursor off (in menus the game already has a UI mode)
    if mode == "game" then
        pcall(function()
            if pc.bShowMouseCursor then return end
            WBL():SetInputMode_GameAndUIEx(pc, nil, 0, false, false)
            pc.bShowMouseCursor = true
            S.setInput = true
        end)
    end
    return true
end

local function Close(restore)
    local r = S.rootPath and Root()
    if r then pcall(function() r:RemoveFromParent() end) end
    local setInput = S.setInput
    S.open, S.rootPath, S.actions, S.fields, S.setInput, S.confirm = false, nil, {}, {}, false, nil
    if not (restore and setInput) then return end
    local pc = Kit.PC()
    if not pc then return end
    -- the game's own "back to playing" input (what closing the Esc menu calls); plain engine calls if it is not there
    if not pcall(function() pc["Misery Game Input"](pc) end) then
        pcall(function() WBL():SetInputMode_GameOnly(pc, false) end)
    end
    pcall(function() pc.bShowMouseCursor = false end)
end

-- the Esc menu pauses a solo game and sits above the HUD: close it first, open the panel a moment later
local function RequestOpen(now)
    local pc = Kit.PC()
    local esc = false
    pcall(function() esc = pc and V(pc.EscMenu) end)
    if esc then
        pcall(function() pc:ToggleInGameMenu() end)
        S.openAt = now + 0.1
        return
    end
    Open()
end

local function Do(a, now)
    if a.k == "open" then
        if not S.open then RequestOpen(now) end
        return
    end
    if not S.open then return end
    local mod = FindMod(S.modName)
    if a.k == "close" then Close(true)
    elseif a.k == "view" then S.view, S.modName, S.confirm = "mod", a.mod, nil; Refill()
    elseif a.k == "back" then S.view, S.confirm = "list", nil; Refill()
    elseif a.k == "fold" then S.collapsed[a.cat] = not S.collapsed[a.cat]; Refill(true)
    elseif a.k == "enable" then
        local m = FindMod(a.mod)
        if m and not Menu.SetEnabled(m.name, not m.on) then Log("could not write mods.txt") end
        S.mods = Menu.Discover()
        Refill(true)
    elseif a.k == "resetall" or a.k == "reset" then
        local what = a.k == "reset" and "mod" or "all"
        if S.confirm == what and now < (S.confirmAt or 0) then           -- second click within 4 s
            S.confirm = nil
            local n = what == "all" and Menu.ResetAll() or (mod and Menu.Reset(mod) or 0)
            Log("reset " .. (what == "all" and "all mods" or S.modName) .. ": " .. n .. " value(s)")
            S.mods = Menu.Discover()
        else
            S.confirm, S.confirmAt = what, now + 4
        end
        Refill(true)
    elseif a.k == "bool" and mod then
        if Menu.Write(mod, a.s, not a.s.value) then
            local row = RowAt(a.row)
            if row then pcall(function() SetBtnText(LastOf(row), a.s.value and T("on") or T("off")) end) end
        end
    elseif a.k == "step" and mod then
        local s = a.s
        local v = Menu.Clamp(s, s.value + a.d * ((s.step and s.step > 0) and s.step or 1))
        if v ~= s.value and Menu.Write(mod, s, v) then
            local row = RowAt(a.row)
            if row then pcall(function() FieldOf(row):SetText(FText(Lib.Format(v))) end) end
        end
    end
end

-- while open, 5 times a second: typed numbers (applied when the field loses focus) and "is the panel still there"
local function Poll()
    if not Root() then return end
    if S.mode == "game" then
        local esc = false
        pcall(function() local pc = Kit.PC(); esc = pc and V(pc.EscMenu) end)
        if esc then Close(false) return end                              -- Esc menu came up: the game owns input now
    end
    local mod = FindMod(S.modName)
    for _, f in ipairs(mod and S.fields or {}) do
        pcall(function()
            local w = FieldOf(RowAt(f.row))
            if w:HasKeyboardFocus() == true then f.typing = true return end
            if not f.typing then return end
            f.typing = false
            local n = tonumber((w:GetText():ToString():gsub(",", ".")))
            if n and n == n then
                local v = Menu.Clamp(f.s, n)
                if v ~= f.s.value then Menu.Write(mod, f.s, v) end
            end
            w:SetText(FText(Lib.Format(f.s.value)))
        end)
    end
end

-- ---------------------------------------------------------------- the two entry buttons
local function CloneButton(pc, template, text)
    local b = WBL():Create(pc, template:GetClass(), pc)
    for _, k in ipairs({ "ButtonStyle", "TextFont", "TextColor", "NormalStyle" }) do pcall(function() b[k] = template[k] end) end
    SetBtnText(b, text)
    return b
end
local function HasOurs(panel)
    for i = 0, panel:GetChildrenCount() - 1 do
        local found = false
        pcall(function() found = panel:GetChildAt(i).ButtonText:ToString() == T("button") end)
        if found then return true end
    end
    return false
end

-- title screen: BP_MainMenu's canvas holds FEEDBACK (anchor and alignment 1,1; offsets -10,-10,200,45) and MORE GAMES
-- left of it (read from the cooked asset). Ours goes right above FEEDBACK: same slot, alignment Y 2.2.
local function InjectMain(mm)
    local fb = mm.BP_FeedbackButton
    local canvas = fb:GetParent()
    menuSeen = true
    if HasOurs(canvas) then return end
    local b = CloneButton(mm:GetOwningPlayer(), fb, T("button"))
    local slot = canvas:AddChildToCanvas(b)
    slot:SetAnchors({ Minimum = { X = 1, Y = 1 }, Maximum = { X = 1, Y = 1 } })
    slot:SetAlignment({ X = 1, Y = 2.2 })
    slot:SetOffsets({ Left = -10, Top = -10, Right = 200, Bottom = 45 })
    Log("button added to the main menu")
end

-- Esc menu: made new on every Esc (ToggleInGameMenu creates BP_InGameMenu). Same place and technique as ModConfig's
-- button: after "main menu" in the start page's button column, and the plate behind grows by one button.
local function InjectPause(pc)
    local start = pc.EscMenu.BP_InGameStartMenu
    local template = start.BP_MenuButton_MainMenu
    local box = template:GetParent()
    if HasOurs(box) then return end
    local b = CloneButton(pc, template, T("button"))
    local slot, from = box:AddChildToVerticalBox(b), template.Slot
    pcall(function() slot:SetPadding(from.Padding) end)
    pcall(function() slot:SetSize(from.Size) end)
    pcall(function() slot:SetHorizontalAlignment(from.HorizontalAlignment) end)
    pcall(function() slot:SetVerticalAlignment(from.VerticalAlignment) end)
    pcall(function()
        local h = template:GetDesiredSize().Y
        h = (type(h) == "number" and h > 0) and h or 46
        local w = box
        for _ = 1, 6 do
            w = w:GetParent()
            if not V(w) then return end
            if ClassName(w) == "SizeBox" and w.bOverride_HeightOverride then
                w:SetHeightOverride(w.HeightOverride + h)
                local c = w:GetContent()
                if V(c) and ClassName(c) == "Border" then return end
            end
        end
    end)
end

-- ---------------------------------------------------------------- wiring
local function Safe(what, fn, ...)
    local ok, err = pcall(fn, ...)
    if not ok then Log(what .. ": " .. tostring(err)) end
    return ok
end

local function Step(now)
    if S.toggle then
        S.toggle = false
        if S.open then Safe("close", Close, true) else Safe("open", RequestOpen, now) end
    end
    if S.openAt and now >= S.openAt then S.openAt = nil; Safe("open", Open) end
    if S.pauseTries > 0 then                                             -- Esc was pressed: the new menu is there within a tick or two
        S.pauseTries = S.pauseTries - 1
        local pc = Kit.PC()
        local there = false
        pcall(function() there = pc and V(pc.EscMenu) and V(pc.EscMenu.BP_InGameStartMenu) end)
        if there and Safe("esc menu button", InjectPause, pc) then S.pauseTries = 0 end
    end
    -- the title menu can be built before its Construct hook binds: look for it until the hook is on, and once after
    if not scanned and now >= S.scanAt then
        S.scanAt = now + 2
        scans = scans + 1
        if scans >= 30 or menuSeen then scanned = true end              -- a lookup that misses is not free: one minute at most
        local bound = M.hooks[S.mainHook] and M.hooks[S.mainHook].bound
        pcall(function()
            local mm = FindFirstOf("BP_MainMenu_C")
            if V(mm) then Safe("main menu button", InjectMain, mm) end
        end)
        if bound then scanned = true end
    end
    if #S.queue > 0 then
        local q = S.queue
        S.queue = {}
        for _, name in ipairs(q) do
            local a = name == OPEN and { k = "open" } or S.actions[name]
            if a then Safe("click", Do, a, now) end
        end
    end
    if S.open and now >= (S.pollAt or 0) then
        S.pollAt = now + 0.2
        Safe("poll", Poll)
    end
end
Menu.Step = Step

function Menu.Start(mod, opts)
    M, Log = mod, mod.Log
    opts = opts or {}
    Menu.Lang = opts.lang or Menu.Lang
    Menu.Dir = opts.modsDir or Menu.Dir
    -- WriteValue rings the framework's bell (ModRef) so that framework mods re-read their config at once. ModRef keeps
    -- quiet for 8 s after it loads, so load it now, not on the first click.
    pcall(require, "ModRef")
    M:Hook(CLICK, function(ctx)
        local w = ctx:get()
        local name = w:GetFullName()
        if S.actions[name] then S.queue[#S.queue + 1] = name
        else                                                 -- our two entry buttons; the hook must never throw (10 errors = off)
            local ok, text = pcall(function() return w.ButtonText:ToString() end)
            if ok and text == T("button") then S.queue[#S.queue + 1] = OPEN end
        end
    end)
    M:Hook(MAIN_CONSTRUCT, function(ctx) InjectMain(ctx:get()) end)
    S.mainHook = #M.hooks
    M:Hook(TOGGLE_ESC, function() S.pauseTries = 6 end)
    local mainHook = S.mainHook
    M:OnWorld(function() Fresh(); S.mainHook = mainHook end)             -- old widgets are gone with the level: strings only
    -- the key callback runs outside the game thread: it only raises a flag
    pcall(function() RegisterKeyBind(opts.key or Key.F10, function() S.toggle = true end) end)
    M:Every(0.05, "menu", Step)
    Log("ready: F10, Esc menu and main menu button \"" .. T("button") .. "\"")
end

return Menu
