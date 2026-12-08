-- MiseryMenu: the "МОДЫ" panel (replaces the Nexus ModConfig mod). One host mod owns it (Mods/MiseryMenu), because every
-- UE4SS mod has its own Lua state.
--   main menu: button "МОДЫ" bottom right (above FEEDBACK) -> a centred window, mod list left, the selected mod right
--   in game:   F9 or Esc > "МОДЫ" -> panel on the right 35 %, the world stays visible and live for previewing
-- It lists every mod folder except the system ones (Scripts/main.lua or an annotated config.ini): on/off switch (mods.txt + enabled.txt, the
-- same way the launcher does it; applies after a restart), title, "; @desc", "; @version" and all settings. Values go
-- to the same config.ini through Kit.Config.WriteValue, which bumps MISERY_ConfigWrites, so each mod's Settings:Poll
-- applies them live. Reset buttons copy values back from config.default.ini.
-- Safety: no UObject is kept between ticks. Only strings are stored (the root widget's path, button names, row
-- numbers); widgets are found again from the root each time. Every clickable is a clone of the game's BP_MenuButton, so
-- one hook on its click event is enough: the hook only queues the button's name and a Kit step does the work.
local Kit = require("MiseryKit")
local V = Kit.V

-- config.ini reading and writing: the kit's own (MiseryKit 2), so the panel works without ModdingFramework
local Lib = Kit.Config

local Menu = { Dir = "ue4ss/Mods", Lang = "ru", startOn = {} }
-- not shown and never switchable: the panel itself and what everything else needs
Menu.PROTECTED = { MiseryMenu = true, ModdingFramework = true, BPModLoaderMod = true, BPML_GenericFunctions = true, shared = true }

local TEXT = {
    ru = { button = "МОДЫ", title = "МОДЫ", close = "ЗАКРЫТЬ", back = "< НАЗАД", on = "ВКЛ", off = "ВЫКЛ",
        hint = "Модов: %d.", foot = "F9 открывает и закрывает это окно. Настройки применяются сразу, включение и выключение модов - после перезапуска игры.", offTag = "выкл", restart = "применится после перезапуска игры",
        resetAll = "СБРОСИТЬ НАСТРОЙКИ ВСЕХ МОДОВ", resetMod = "СБРОСИТЬ НАСТРОЙКИ МОДА", sure = "ТОЧНО СБРОСИТЬ? НАЖМИ ЕЩЁ РАЗ",
        version = "версия %s", folder = "папка %s", enabled = "Мод включён", groupOn = "ВКЛЮЧЕНЫ", groupOff = "ВЫКЛЮЧЕНЫ",
        noSettings = "У этого мода нет настроек.", search = "Поиск...", nothing = "Ничего не найдено." },
    en = { button = "MODS", title = "MODS", close = "CLOSE", back = "< BACK", on = "ON", off = "OFF",
        hint = "Mods: %d.", foot = "F9 opens and closes this window. Settings apply at once, mod on/off after the game restarts.", offTag = "off", restart = "applies after the game restarts",
        resetAll = "RESET SETTINGS OF ALL MODS", resetMod = "RESET THIS MOD'S SETTINGS", sure = "REALLY RESET? CLICK AGAIN",
        version = "version %s", folder = "folder %s", enabled = "Mod enabled", groupOn = "ENABLED", groupOff = "DISABLED",
        noSettings = "This mod has no settings.", search = "Find a mod or setting...", nothing = "Nothing found." },
}
local function T(key, ...)
    local s = (TEXT[Menu.Lang] or TEXT.en)[key] or TEXT.en[key] or key
    return select("#", ...) > 0 and string.format(s, ...) or s
end
Menu.T = T
-- our entry button in either language: the language can change while an old button is still on screen
function Menu.IsOurButton(text) return text == TEXT.ru.button or text == TEXT.en.button end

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

local MODLINE = "^[ \t\r\n]*([^;: \t\r\n][^:]-)[ \t\r\n]*:[ \t\r\n]*([01])[ \t\r\n]*$"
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
            line = line:gsub("[01]([ \t\r\n]*)$", (on and "1" or "0") .. "%1")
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

-- (ASCII classes on purpose: %l / %u match UTF-8 bytes of Cyrillic in some locales)
-- a folder name as a title: "GraphicsMax" -> "Graphics Max", "QOLTweaks" -> "QOL Tweaks", "Snow_Tracks" -> "Snow Tracks"
function Menu.Pretty(name)
    local s = name:gsub("[_%-]+", " "):gsub("([a-z])([A-Z])", "%1 %2"):gsub("([A-Z])([A-Z][a-z])", "%1 %2"):gsub("([A-Za-z])(%d)", "%1 %2")
    return (s:gsub("^[ \t\r\n]+", ""):gsub("[ \t\r\n]+$", ""))
end

function Menu.Discover()
    local state, list = Menu.ModsTxt(), {}
    for _, name in ipairs(Folders()) do
        local dir = Menu.Dir .. "/" .. name
        local cfg = dir .. "/config.ini"
        local okD, d = pcall(function() return Lib and Lib.Describe(cfg) end)
        if not (okD and type(d) == "table") then d = nil end
        local tr = d and d.tr and d.tr[Menu.Lang]                  -- the mod's own "; @tr" translations, if any
        if tr then Lib.Localize(d, Menu.Lang) end
        local script = Exists(dir .. "/Scripts/main.lua")
        if (d or script) and not Menu.PROTECTED[name] then
            local text = "\n" .. (d and ReadFile(cfg) or "")
            local m = { name = name, dir = dir, path = d and cfg or nil, settings = d and d.settings or {}, script = script,
                title = d and d.title or Menu.Pretty(name),
                desc = tr and tr.desc or text:match("\n[ \t\r\n]*;[ \t\r\n]*@desc[ \t\r\n]+([^\n]+)"), version = text:match("\n[ \t\r\n]*;[ \t\r\n]*@version[ \t\r\n]+([^\n]+)") }
            m.on = state[name] == true or Exists(dir .. "/enabled.txt")
            if Menu.startOn[name] == nil then Menu.startOn[name] = m.on end     -- what this game session started with
            m.changed = m.on ~= Menu.startOn[name]
            for k, h in text:gmatch("\n[ \t\r\n]*;[ \t\r\n]*@help[ \t\r\n]+([^ \t\r\n]+)[ \t\r\n]+([^\n]+)") do  -- hover text for each setting
                for _, s in ipairs(m.settings) do if s.key == k and not (tr and tr.help[k]) then s.help = h end end
            end
            m.hasDefaults = #m.settings > 0 and Exists(dir .. "/config.default.ini")
            list[#list + 1] = m
        end
    end
    table.sort(list, function(a, b)                                     -- on first, then by title
        if a.on ~= b.on then return a.on end
        local x, y = a.title:lower(), b.title:lower()
        if x ~= y then return x < y end
        return a.name < b.name
    end)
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
local FONTS = "/Game/Blueprints/ThirdPerson/Widgets/Fonts/"
local TITLE_FONT = FONTS .. "Capture_it_Font.Capture_it_Font"
-- the game's settings screens use it for labels. Capitals only (as Capture_it), so sentences (description, notes) pass
-- face = false and stay in the engine's default font, which has lower case.
local BODY_FONT = FONTS .. "Oldtimer-GOPpg_Font.Oldtimer-GOPpg_Font"
-- Ithaca reads as a pixel font. Small text uses the launcher face (Oldtimer, capitals) too
local TEX = "/Game/Textures/GUI/"
-- the textures the launcher already matches to the game's look (launcher-rs/web/index.html): button plate, small plate,
-- group bar, input plate, wire separator, switch on/off. Margins = the 9-slice border as a fraction of the texture.
local SK = {
    btn = { TEX .. "IngameMenu/T_IngameMenu_5.T_IngameMenu_5", 0.035, 0.286 },
    small = { TEX .. "ItemToolTip/T_ItemTooltip_4.T_ItemTooltip_4", 0.051, 0.227 },
    bar = { TEX .. "IngameMenu/T_IngameMenu_3.T_IngameMenu_3", 0.096, 0 },
    field = { TEX .. "Control/T_KeybindButton.T_KeybindButton", 0.044, 0.179 },
    wire = { TEX .. "ItemToolTip/T_ItemTooltip_5.T_ItemTooltip_5" },
}
local SW_ON, SW_OFF = TEX .. "GameSettings/T_GameSettings_2.T_GameSettings_2", TEX .. "GameSettings/T_GameSettings_3.T_GameSettings_3"
-- the launcher's lever (sw_on/sw_off = T_GameSettings_2/3, checked pixel for pixel), the round lamps next to it, and the
-- slider's track and handle (slider_track/thumb = T_ControlsSettings_2/3)
local BAR, THUMB = TEX .. "Control/T_ControlsSettings_2.T_ControlsSettings_2", TEX .. "Control/T_ControlsSettings_3.T_ControlsSettings_3"
-- the launcher's scrollbar: ribbed rebar thumb (T_ItemTooltip_6) on a dark track
local REBAR = TEX .. "ItemToolTip/T_ItemTooltip_6.T_ItemTooltip_6"
local FILL = { SizeRule = 1, Value = 1 }
-- launcher palette: ink #d8d4cb, dim #8d877c, muted amber, game red
local WHITE, DIM, AMBER = { R = 0.85, G = 0.83, B = 0.80, A = 1 }, { R = 0.55, G = 0.53, B = 0.49, A = 1 }, { R = 0.79, G = 0.62, B = 0.32, A = 1 }
local RED = { R = 0.72, G = 0.16, B = 0.11, A = 1 }
local CLEAR, SELECTED, BTN_BG = { R = 0, G = 0, B = 0, A = 0 }, { R = 0.72, G = 0.16, B = 0.11, A = 0.35 }, { R = 1, G = 1, B = 1, A = 0.07 }
local DOT_OFF = { R = 0.55, G = 0.53, B = 0.49, A = 0.35 }
local PLATE_TINT = { R = 1, G = 1, B = 1, A = 1 }
local LIST_ON, LIST_OFF = PLATE_TINT, { R = 0.62, G = 0.62, B = 0.62, A = 1 }     -- list buttons: selected = lighter
local BEIGE = { R = 0.66, G = 0.61, B = 0.50, A = 1 }                            -- footer note
local GAME_WIDTH = 0.35                  -- in game: the right 35 % of the screen, the world stays visible on the left
local PANEL_W, PANEL_H, LIST_W = 1400, 800, 400   -- title screen: a centred window (canvas units = 1080p pixels)
local ROW_H, CTRL_H = 30, 26
local FILLED, CENTER, LEFT = 0, 2, 1     -- slot alignment
local COLLAPSED, NO_HIT = 1, 3           -- ESlateVisibility
local OPEN = "@open"

local M, Log
local S
local scanned = false      -- survives level changes: once the Construct hook is bound nothing has to be looked for
local menuSeen = false     -- the title menu was built and no HUD has been seen since
local scans = 0
local function Fresh()
    S = { open = false, actions = {}, fields = {}, queue = {}, listRow = {}, collapsed = S and S.collapsed or {}, query = S and S.query or "",
        folded = S and S.folded or false, dx = S and S.dx or 0, dy = S and S.dy or 0,   -- whole panel: folded to its title row, dragged by (dx, dy)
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
-- everything one build needs, looked up in this frame and dropped with it
local function Ctx(pc, tree)
    local ctx = { pc = pc, tree = tree, btnClass = Kit.Asset(BUTTON), id = math.random(100000000, 999999999),
        body = Kit.Asset(BODY_FONT), head = Kit.Asset(TITLE_FONT), small = Kit.Asset(BODY_FONT) or false, skin = {} }
    ctx.bar, ctx.thumb = Kit.Asset(BAR) or false, Kit.Asset(THUMB) or false
    ctx.rebar = Kit.Asset(REBAR) or false
    for k, v in pairs(SK) do                                                -- a missing texture = flat fallback for that part
        local tex = Kit.Asset(v[1])
        if tex then ctx.skin[k] = { tex, v[2], v[3] } end
    end
    return ctx.btnClass and ctx or nil
end

local function SetBtnText(b, text)
    b.ButtonText = FText(text)
    pcall(function() b.Text:SetText(FText(text)) end)
end
-- Fonts, brushes and styles are only ever changed IN PLACE, one plain field at a time, on a widget that is not in the
-- tree yet. Never SetFont / SetStyle: FSlateFontInfo and FSlateBrush hold native shared pointers that Lua cannot
-- fill, and passing one by value through a UFunction crashed the game (10:54 dump: SetFont).
local function Face(font, size, face)
    pcall(function() font.Size = size end)
    if face then pcall(function() font.FontObject = face end) end
end
local function Paint(color, c, a)
    local sc = color.SpecifiedColor
    sc.R, sc.G, sc.B, sc.A = c.R, c.G, c.B, a or c.A
    pcall(function() color.ColorUseRule = 0 end)
end
-- the game button without its own look: nothing at rest, a dim red wash under the cursor. BP_MenuButton's
-- PreConstruct does RootButton:SetStyle(ButtonStyle), so the variable is what has to change; the button's own style
-- too, in case PreConstruct has already run.
local function Flat(b)
    for _, style in ipairs({ function() return b.ButtonStyle end, function() return b.RootButton.WidgetStyle end }) do
        pcall(function()
            local st = style()
            Paint(st.Normal.TintColor, RED, 0)
            Paint(st.Hovered.TintColor, RED, 0.2)
            Paint(st.Pressed.TintColor, RED, 0.38)
        end)
    end
end
local function Place(slot, h, v, pad)
    pcall(function() slot:SetHorizontalAlignment(h) end)
    pcall(function() slot:SetVerticalAlignment(v) end)
    if pad then pcall(function() slot:SetPadding({ Left = pad.Left or 0, Top = pad.Top or 0, Right = pad.Right or 0, Bottom = pad.Bottom or 0 }) end) end
end

-- a Border's brush from a game texture, fields written in place (never SetBrush: FSlateBrush has native members).
-- skin = { texture, marginX, marginY }; mode 1 = 9-slice box, 3 = plain image. Returns false if it could not be done.
local function Skin(border, skin, mode, color)
    if not skin then return false end
    local ok = pcall(function()
        border:SetBrushFromTexture(skin[1])
        local br = border.Background
        br.DrawAs = mode or 1
        if skin[2] then
            local m = br.Margin
            m.Left, m.Right, m.Top, m.Bottom = skin[2], skin[2], skin[3], skin[3]
        end
    end)
    if ok then pcall(function() border:SetBrushColor(color or PLATE_TINT) end) end
    return ok
end

local function Text(ctx, str, size, color, wrap, face)
    local t = New(ctx, "TextBlock")
    if face == nil then face = ctx.body end
    pcall(function() Face(t.Font, size or 14, face) end)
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
            slot:SetVerticalAlignment(CENTER)
            slot:SetPadding({ Left = i == 1 and 0 or 6, Top = 0, Right = 0, Bottom = 0 })
        end)
    end
    return hb
end
-- Every clickable is SizeBox > Overlay > [0] tint, [1] a clone of the game's menu button with no text, [2] our own
-- content, which lets clicks through. (The button's own text sits in a ScaleBox and grows with the button: that was
-- the giant caps.) The clone's name -> action is all we remember of it. o: w, h, align, pad, bg
local function Click(ctx, action, content, o)
    o = o or {}
    local b = WBL():Create(ctx.pc, ctx.btnClass, ctx.pc)
    SetBtnText(b, "")
    Flat(b)
    S.actions[b:GetFullName()] = action
    local ov, bg = New(ctx, "Overlay"), New(ctx, "Border")
    if not Skin(bg, o.skin, 1, o.tint) then pcall(function() bg:SetBrushColor(o.skin and BTN_BG or o.bg or CLEAR) end) end
    Place(ov:AddChildToOverlay(bg), FILLED, FILLED)
    Place(ov:AddChildToOverlay(b), FILLED, FILLED)
    pcall(function() content:SetVisibility(NO_HIT) end)
    Place(ov:AddChildToOverlay(content), o.align or CENTER, CENTER, o.pad)
    pcall(function() ov:SetClipping(1) end)
    local box = New(ctx, "SizeBox")
    box:SetHeightOverride(o.h or CTRL_H)
    if o.w then box:SetWidthOverride(o.w) end
    box:SetContent(ov)
    return box
end
local function Btn(ctx, text, action, o)
    o = o or {}
    o.skin = ctx.skin[o.small and "small" or "btn"] or false
    return Click(ctx, action, Text(ctx, text, o.size or 13, o.color or WHITE, false), o)
end

-- back to playing: undo what Open set (look lock is a counter, so reset it rather than -1 on every path)
local function RestoreInput()
    local pc = Kit.PC()
    if not pc then return end
    if not pcall(function() pc["Misery Game Input"](pc) end) then
        pcall(function() WBL():SetInputMode_GameOnly(pc, false) end)
    end
    pcall(function() pc.bShowMouseCursor = false end)
    pcall(function() pc:ResetIgnoreLookInput() end)
end

-- root Border -> column: [0] header, [1] hint, [2] body = HorizontalBox: [0] SizeBox > list ScrollBox, [1] details
-- ScrollBox. Found again from the root's path on every use.
-- Mods/MiseryMenu/open.txt exists while the panel is open over the game: other mods (own Lua states) read it,
-- e.g. StatusBar stays visible to preview its settings instead of hiding as for any menu
local OPEN_FLAG = "ue4ss/Mods/MiseryMenu/open.txt"
local function Flag(on)
    if on then local f = io.open(OPEN_FLAG, "w"); if f then f:write("1"); f:close() end
    else os.remove(OPEN_FLAG) end
end
local function Root()
    if not S.rootPath then return nil end
    local r = Kit.Find(S.rootPath)
    if V(r) then return r end
    local hadInput = S.setInput
    S.open, S.rootPath, S.actions, S.fields, S.setInput = false, nil, {}, {}, false  -- gone (level change): drop the path at once
    if hadInput then RestoreInput() end
    Flag(false)
    return nil
end
local function Pane(i)
    local r = Root()
    local w = r and r:GetContent():GetChildAt(2):GetChildAt(i)
    return V(w) and w or nil
end
local function ListBox() return Pane(0) end
local function List()
    local box = ListBox()
    local s = box and box:GetContent()
    return V(s) and s or nil
end
local function Details() return Pane(1) end
local function RowAt(i)
    local s = Details()
    local row = s and s:GetChildAt(i)
    return V(row) and row or nil
end
local function FieldOf(row) return row:GetChildAt(2):GetContent():GetContent() end                        -- label, <, [plate > field], >
-- bool row: [lever click area, lamp, (icon), label]
local function SwitchOf(row) return row:GetChildAt(0):GetContent():GetChildAt(2):GetContent() end   -- the lever picture
local function SliderOf(row) return row:GetChildAt(1):GetContent() end                                -- number row: label, slider, [plate > field]

local function FindMod(name)
    for _, m in ipairs(S.mods or {}) do if m.name == name then return m end end
end
local function Forget(pane)
    for k, a in pairs(S.actions) do if a.pane == pane then S.actions[k] = nil end end
end
local function Rows(scroll)
    local n = 0
    return function(w, top)
        local slot = scroll:AddChild(w)
        pcall(function() slot:SetPadding({ Left = 0, Top = top or 1, Right = 10, Bottom = 1 }) end)
        n = n + 1
        return n - 1
    end
end

-- the game's own switch picture (T_GameSettings_2 on / _3 off) as the content of a click area. Texture and size are set
-- before the image enters the tree; a click swaps the texture only (Do, same frame lookup).
local function SwitchTex(on) return Kit.Asset(on and SW_ON or SW_OFF) end
local function Switch(ctx, action, on)
    local img, box = New(ctx, "Image"), New(ctx, "SizeBox")
    local tex = SwitchTex(on)
    if tex then
        pcall(function() img:SetBrushFromTexture(tex, false) end)
        pcall(function() local sz = img.Brush.ImageSize; sz.X, sz.Y = 56, 56 end)
    end
    box:SetWidthOverride(56); box:SetHeightOverride(56); box:SetContent(img)
    if not tex then                                                           -- no texture: the old text box
        return Btn(ctx, on and T("on") or T("off"), action, { w = 70 })
    end
    return Click(ctx, action, box, { w = 60, h = 60 })
end
-- the launcher's bool row: lever (its picture has the lamp), then the label
local function BoolRow(ctx, action, on, label, icon)
    local hb = New(ctx, "HorizontalBox")
    local function put(w, fill, left)
        local slot = hb:AddChildToHorizontalBox(w)
        pcall(function()
            if fill then slot:SetSize(FILL) end
            slot:SetVerticalAlignment(CENTER)
            slot:SetPadding({ Left = left, Top = 0, Right = 0, Bottom = 0 })
        end)
    end
    put(Switch(ctx, action, on), false, 0)
    -- the lever picture already has its lamp (sw_on/sw_off are lever + LED): no second lamp
    if icon then put(icon, false, 8) end
    put(label, true, 10)
    return hb
end
-- a Slider styled with the game's track and handle. Everything is written field by field on the widget that is not in
-- the tree yet: scalars and the texture pointer only, never a struct (FSliderStyle / FSlateBrush hold native members).
local function Brush(b, tex, w, h)
    pcall(function() b.ResourceObject = tex end)
    pcall(function() b.bHasUObject = true end)
    pcall(function() b.DrawAs = 3; b.ImageType = 1 end)
    pcall(function() local sz = b.ImageSize; sz.X, sz.Y = w, h end)
    pcall(function() Paint(b.TintColor, PLATE_TINT) end)
end
local function Slider(ctx, s)
    local sl = New(ctx, "Slider")
    pcall(function() sl.MinValue = s.min; sl.MaxValue = s.max; sl.StepSize = (s.step and s.step > 0) and s.step or 0 end)
    pcall(function() sl.MouseUsesStep = true; sl.Value = s.value end)
    pcall(function()
        local st = sl.WidgetStyle
        for _, k in ipairs({ "NormalBarImage", "HoveredBarImage", "DisabledBarImage" }) do Brush(st[k], ctx.bar, 329, 12) end
        for _, k in ipairs({ "NormalThumbImage", "HoveredThumbImage", "DisabledThumbImage" }) do Brush(st[k], ctx.thumb, 34, 23) end
        st.BarThickness = 12
    end)
    return sl
end
-- scroll box styled like the launcher: field by field before it enters the tree, nothing when the texture is missing
local function Scroll(ctx)
    local sb = New(ctx, "ScrollBox")
    if not ctx.rebar then return sb end
    pcall(function() sb.ScrollbarThickness.X, sb.ScrollbarThickness.Y = 14, 14 end)
    pcall(function()
        local st = sb.WidgetBarStyle
        for _, k in ipairs({ "NormalThumbImage", "HoveredThumbImage", "DraggedThumbImage" }) do Brush(st[k], ctx.rebar, 14, 60) end
        for _, k in ipairs({ "VerticalBackgroundImage", "VerticalTopSlotImage", "VerticalBottomSlotImage" }) do
            pcall(function() local b = st[k]; b.DrawAs = 2; Paint(b.TintColor, { R = 0, G = 0, B = 0, A = 0.55 }) end)
        end
    end)
    return sb
end
-- thin wire line between settings (T_ItemTooltip_5), plain image, nothing when the texture is missing
local function Sep(ctx)
    local line, box = New(ctx, "Border"), New(ctx, "SizeBox")
    Skin(line, ctx.skin.wire, 3, { R = 1, G = 1, B = 1, A = 0.5 })
    box:SetHeightOverride(6); box:SetContent(line)
    return box
end

-- left: one short row per mod, on first. The square is the on/off state; the switch itself is on the right.
-- search: lower case for Latin and Cyrillic (string.lower leaves UTF-8 Cyrillic alone)
local function Low(s)
    return (tostring(s or ""):gsub("[A-Z]", function(c) return string.char(c:byte() + 32) end)
        :gsub("\208([\144-\159])", function(c) return "\208" .. string.char(c:byte() + 32) end)
        :gsub("\208([\160-\175])", function(c) return "\209" .. string.char(c:byte() - 32) end)
        :gsub("\208\129", "\209\145"))
end
local function Hit(text) return S.query ~= "" and Low(text):find(S.query, 1, true) ~= nil end
local function SettingHit(s) return Hit(s.label) or Hit(s.key) or Hit(s.help) or Hit(s.category) end
Menu.Low = Low
local function FillList(ctx, list)
    Forget("list")
    S.listRow, S.listSkin = {}, ctx.skin.small and true or false
    list:ClearChildren()
    local Row = Rows(list)
    local group, shown = nil, 0
    for _, m in ipairs(S.mods) do
        local found = {}                                                 -- settings that match, shown under the mod
        if S.query ~= "" then for _, s in ipairs(m.settings or {}) do if SettingHit(s) then found[#found + 1] = s end end end
        if S.query == "" or Hit(m.title) or Hit(m.name) or Hit(m.desc) or #found > 0 then
        shown = shown + 1
        if m.on ~= group then
            group = m.on
            Row(Text(ctx, T(group and "groupOn" or "groupOff"), 12, DIM, false), 10)
        end
        local label = New(ctx, "HorizontalBox")                          -- name, and a small dim "выкл" right after it
        local function put(w, left)
            local slot = label:AddChildToHorizontalBox(w)
            pcall(function() slot:SetVerticalAlignment(CENTER); slot:SetPadding({ Left = left, Top = 0, Right = 0, Bottom = 0 }) end)
        end
        put(Text(ctx, m.title, 16, m.on and WHITE or DIM, false), 0)
        if not m.on then put(Text(ctx, T("offTag"), 13, DIM, false, ctx.small), 8) end
        local sel = m.name == S.modName
        S.listRow[m.name] = Row(Click(ctx, { k = "view", mod = m.name, pane = "list" }, label,
            { h = ROW_H + 4, align = LEFT, pad = { Left = 12, Right = 10 }, bg = sel and SELECTED or CLEAR,
              skin = ctx.skin.small or false, tint = sel and LIST_ON or LIST_OFF }))
        for i, s in ipairs(found) do
            if i > 3 then Row(Text(ctx, string.format("      ... +%d", #found - 3), 12, DIM, false, ctx.small), 0) break end
            Row(Text(ctx, "      " .. (s.label ~= "" and s.label or s.key), 12, AMBER, false, ctx.small), 0)
        end
        end
    end
    if shown == 0 and S.query ~= "" then Row(Text(ctx, T("nothing"), 14, DIM, true, ctx.small), 10) end
    Row(Btn(ctx, S.confirm == "all" and T("sure") or T("resetAll"), { k = "resetall", pane = "list" }, { size = 12 }), 14)
end
-- the selected row's tint, changed in place (no rebuild of 50 rows for one click)
local function Mark(name, on)
    local i, list = S.listRow[name], List()
    if not (i and list) then return end
    local color = S.listSkin and (on and LIST_ON or LIST_OFF) or (on and SELECTED or CLEAR)
    pcall(function() list:GetChildAt(i):GetContent():GetChildAt(0):SetBrushColor(color) end)
end

-- right: the selected mod
local function FillDetails(ctx, det)
    Forget("det")
    S.fields, S.helps = {}, {}
    det:ClearChildren()
    local Row = Rows(det)
    local mod = FindMod(S.modName)
    if not mod then return end
    if not S.wide then Row(Btn(ctx, T("back"), { k = "back", pane = "det" }, { w = 120 })) end
    Row(Text(ctx, mod.title, S.wide and 28 or 24, WHITE, true, ctx.head))
    Row(Text(ctx, (mod.version and (T("version", mod.version) .. "   ") or "") .. T("folder", mod.name), 14, DIM, true, ctx.small))
    if mod.desc then Row(Text(ctx, mod.desc, 17, WHITE, true, ctx.small), 6) end
    if mod.script then
        Row(BoolRow(ctx, { k = "enable", mod = mod.name, pane = "det" }, mod.on, Text(ctx, T("enabled"), 14)), 10)
        Row(Text(ctx, T("restart"), 14, mod.changed and AMBER or DIM, true, ctx.small))
    end
    if #mod.settings == 0 then Row(Text(ctx, T("noSettings"), 15, DIM, true, ctx.small), 10) return end
    for _, g in ipairs(Lib.Groups(mod.settings)) do
        local folded = false
        if g.category then
            local key = mod.name .. "|" .. g.category
            if S.collapsed[key] == nil then S.collapsed[key] = true end           -- categories start folded, as in ModConfig
            folded = S.collapsed[key]
            if folded and S.query ~= "" then                                  -- a search hit inside opens its category
                for _, s in ipairs(g.settings) do if SettingHit(s) then folded = false break end end
            end
            local label = (folded and "+  " or "-  ") .. g.category .. (folded and string.format("  (%d)", #g.settings) or "")
            Row(Click(ctx, { k = "fold", cat = key, pane = "det" }, Text(ctx, label, 14, WHITE, false),
                { align = LEFT, pad = { Left = 18 }, h = 32, skin = ctx.skin.btn or false, bg = BTN_BG }), 10)
        end
        for _, s in ipairs(folded and {} or g.settings) do
            local label = Text(ctx, s.label ~= "" and s.label or s.key, 14, SettingHit(s) and AMBER or nil)
            -- user: the engine tooltip (white Windows box) did not fit the game and stuck after the cursor left. Poll shows
            -- the help in the footer while any part of the row is hovered; the label is made hit-testable for that
            if s.help then pcall(function() label:SetVisibility(0) end) end
            if s.type == "bool" then
                local icon
                if s.icon then                                                  -- "; @icon file label": picture from the mod folder
                    pcall(function()
                        local img, box = New(ctx, "Image"), New(ctx, "SizeBox")
                        box:SetWidthOverride(CTRL_H); box:SetHeightOverride(CTRL_H); box:SetContent(img)
                        local tex = Kit.Static("/Script/Engine.Default__KismetRenderingLibrary"):ImportFileAsTexture2D(ctx.pc, mod.dir .. "/" .. s.icon)
                        if V(tex) then img:SetBrushFromTexture(tex, false) end
                        icon = box
                    end)
                end
                local a = { k = "bool", s = s, pane = "det" }
                a.row = Row(BoolRow(ctx, a, s.value, label, icon), 3)
                if s.help then S.helps[#S.helps + 1] = { row = a.row, text = s.help } end
                Row(Sep(ctx), 0)
            else
                local down, up = { k = "step", s = s, d = -1, pane = "det" }, { k = "step", s = s, d = 1, pane = "det" }
                local field, box, plate = New(ctx, "EditableText"), New(ctx, "SizeBox"), New(ctx, "Border")
                pcall(function() Face(field.WidgetStyle.Font, 14, ctx.body) end)
                pcall(function() Paint(field.WidgetStyle.ColorAndOpacity, WHITE) end)
                pcall(function() field.SelectAllTextWhenFocused = true; field.ClearKeyboardFocusOnCommit = true; field.RevertTextOnEscape = true end)
                pcall(function() field:SetJustification(1) end)
                field:SetText(FText(Lib.Format(s.value)))
                if not Skin(plate, ctx.skin.field, 1) then pcall(function() plate:SetBrushColor(BTN_BG) end) end
                pcall(function() plate:SetPadding({ Left = 6, Top = 2, Right = 6, Bottom = 2 }) end)
                plate:SetContent(field)
                box:SetWidthOverride(88); box:SetHeightOverride(CTRL_H); box:SetContent(plate)
                local ranged = s.min and s.max and s.max > s.min and ctx.bar and ctx.thumb
                local row
                if ranged then                                                  -- label, slider, typed value
                    local sbox = New(ctx, "SizeBox")
                    sbox:SetWidthOverride(210); sbox:SetHeightOverride(CTRL_H); sbox:SetContent(Slider(ctx, s))
                    row = Row(HBox(ctx, label, sbox, box), 3)
                else                                                            -- no range (or no art): < value >
                    row = Row(HBox(ctx, label, Btn(ctx, "<", down, { w = 30, small = true }), box, Btn(ctx, ">", up, { w = 30, small = true })), 3)
                end
                Row(Sep(ctx), 0)
                down.row, up.row = row, row
                if s.help then S.helps[#S.helps + 1] = { row = row, text = s.help } end
                S.fields[#S.fields + 1] = { row = row, s = s, typing = false, ranged = ranged and true or false }
            end
        end
    end
    if mod.hasDefaults then
        Row(Btn(ctx, S.confirm == "mod" and T("sure") or T("resetMod"), { k = "reset", pane = "det" }, { size = 11 }), 14)
    end
end

-- the narrow panel in game shows one pane at a time: the list, or the mod with "< НАЗАД" (two 300 px columns would
-- wrap every label, and two stacked scroll areas of half height show too little of both)
local function Show()
    if S.wide then return end
    local box, det = ListBox(), Details()
    if not (box and det) then return end
    pcall(function() box:SetVisibility(S.view == "mod" and COLLAPSED or 0) end)
    pcall(function() det:SetVisibility(S.view == "mod" and 0 or COLLAPSED) end)
end

local function Refill(doList, doDet, keepScroll)
    local list, det, pc = List(), Details(), Kit.PC()
    if not (list and det and pc) then return end
    local ctx = Ctx(pc, det:GetOuter())
    if not ctx then return end
    for _, p in ipairs({ { doList, list, FillList }, { doDet, det, FillDetails } }) do
        if p[1] then
            local off
            if keepScroll then pcall(function() off = p[2]:GetScrollOffset() end) end
            p[3](ctx, p[2])
            if off then pcall(function() p[2]:SetScrollOffset(off) end) end
        end
    end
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

-- The panel's canvas slot from S.dx, S.dy and S.folded. In game the slot stays stretched on the right 35 %, so moving
-- it is only an offset; folded = no vertical stretch and the title row's height. Rows 1..3 (search, body, footer) hide.
local FOLD_H = 92
local function Layout()
    local r = Root()
    if not r then return end
    local cs = r.Slot
    if S.mode == "game" then
        cs:SetAnchors({ Minimum = { X = 1 - GAME_WIDTH, Y = 0 }, Maximum = { X = 1, Y = S.folded and 0 or 1 } })
        cs:SetOffsets({ Left = S.dx, Top = S.dy, Right = -S.dx, Bottom = S.folded and FOLD_H or -S.dy })
    else                                                                -- centred window: keep its top edge where it was
        local h = S.folded and FOLD_H or PANEL_H
        cs:SetOffsets({ Left = S.dx, Top = S.dy - (PANEL_H - h) / 2, Right = PANEL_W, Bottom = h })
    end
    local col = r:GetContent()
    for i = 1, 3 do
        local w = col:GetChildAt(i)
        if V(w) then w:SetVisibility(S.folded and COLLAPSED or 4) end   -- 4 = shown, children keep their own hit testing
    end
end
-- drag by the title: the title is a click area (a clone of the game's button like every other), and a pressed button
-- keeps the mouse, so "is it pressed" is all that is asked. While pressed the panel follows the cursor.
local function Drag()
    local r = Root()
    local pc = Kit.PC()
    if not (r and pc) then S.grab = nil return end
    local b = r:GetContent():GetChildAt(0):GetChildAt(0):GetContent():GetChildAt(1)   -- title row > SizeBox > Overlay > [plate, button, label]
    if not (V(b) and b.RootButton:IsPressed() == true) then S.grab = nil return end
    local p = Kit.Static("/Script/UMG.Default__WidgetLayoutLibrary"):GetMousePositionOnViewport(pc)
    if not (p and type(p.X) == "number") then return end
    if not S.grab then S.grab = { X = p.X - S.dx, Y = p.Y - S.dy } return end
    local dx, dy = math.max(-1400, math.min(700, p.X - S.grab.X)), math.max(-300, math.min(900, p.Y - S.grab.Y))   -- cannot be lost off screen
    if dx ~= S.dx or dy ~= S.dy then S.dx, S.dy = dx, dy; Layout() end
end
-- the fold button: the game's arrow (T_Arrow_UI points right), turned down = "unfold", up = "fold"
local ARROW = "/Game/SurvivalGameKitV2/Textures/UI/T_Arrow_UI.T_Arrow_UI"
local function ArrowAngle() return S.folded and 90 or -90 end
local function FoldButton(ctx)
    local action, tex = { k = "foldall", keep = true }, Kit.Asset(ARROW)
    S.foldText = not tex
    if not tex then return Btn(ctx, S.folded and "v" or "^", action, { w = 60, h = 28 }) end
    local img, box = New(ctx, "Image"), New(ctx, "SizeBox")
    pcall(function() img:SetBrushFromTexture(tex, false) end)
    pcall(function() local sz = img.Brush.ImageSize; sz.X, sz.Y = 14, 14 end)
    pcall(function() img:SetRenderTransformPivot({ X = 0.5, Y = 0.5 }); img:SetRenderTransformAngle(ArrowAngle()) end)
    box:SetWidthOverride(14); box:SetHeightOverride(14); box:SetContent(img)
    return Click(ctx, action, box, { w = 60, h = 28, skin = ctx.skin.btn or false })
end

local function Open()
    if S.open and Root() then return true end
    local pc = Kit.PC()
    if not pc then return false end
    local canvas, tree, mode = Host(pc)
    local ctx = canvas and V(tree) and Ctx(pc, tree)
    if not ctx then Log("cannot open: no HUD or main menu yet") return false end
    S.mods = Menu.Discover()
    S.wide = mode == "menu"
    if not FindMod(S.modName) then                                      -- the right side is never empty
        S.modName, S.view = S.mods[1] and S.mods[1].name, "list"
    end
    local root = New(ctx, "Border")
    S.actions, S.fields, S.listRow, S.confirm, S.helpShown = {}, {}, {}, nil, nil
    local ok, err = pcall(function()
        local plate = Kit.Asset(PLATE)                                  -- the game's riveted menu plate, 9-sliced
        if plate then
            root:SetBrushFromTexture(plate)
            pcall(function()
                local b, m = root.Background, root.Background.Margin
                b.DrawAs = 1
                -- the launcher's slice: 40 px of the 378x313 texture; drawn at 2/3 size so the screws are ~27 px
                m.Left, m.Right, m.Top, m.Bottom = 0.1058, 0.1058, 0.1278, 0.1278
                b.ImageSize.X, b.ImageSize.Y = 252, 209
            end)
            root:SetBrushColor({ R = 0.75, G = 0.75, B = 0.75, A = 0.97 })
        else
            root:SetBrushColor({ R = 0.02, G = 0.02, B = 0.02, A = 0.9 })
        end
        root:SetPadding({ Left = 32, Top = 28, Right = 26, Bottom = 30 })
        local col = New(ctx, "VerticalBox")
        root:SetContent(col)
        local close = Btn(ctx, T("close"), { k = "close", keep = true }, { w = 110, h = 28 })
        local handle = Click(ctx, { k = "grab", keep = true }, Text(ctx, T("title"), 24, WHITE, false, ctx.head), { h = 34, align = LEFT })   -- the drag handle
        col:AddChildToVerticalBox(HBox(ctx, handle, FoldButton(ctx), close))
        -- row 1: hint and the search field (Poll reads it: col[1] > hbox[1] > SizeBox > Border > EditableText)
        local search, sbox, splate = New(ctx, "EditableText"), New(ctx, "SizeBox"), New(ctx, "Border")
        pcall(function() Face(search.WidgetStyle.Font, 14, ctx.body) end)
        pcall(function() Paint(search.WidgetStyle.ColorAndOpacity, WHITE) end)
        pcall(function() search:SetHintText(FText(T("search"))) end)
        search:SetText(FText(S.query))
        if not Skin(splate, ctx.skin.field, 1) then pcall(function() splate:SetBrushColor(BTN_BG) end) end
        pcall(function() splate:SetPadding({ Left = 8, Top = 3, Right = 8, Bottom = 3 }) end)
        splate:SetContent(search)
        sbox:SetWidthOverride(S.wide and 300 or 220); sbox:SetHeightOverride(CTRL_H); sbox:SetContent(splate)
        col:AddChildToVerticalBox(HBox(ctx, Text(ctx, T("hint", #S.mods), 14, DIM, true, ctx.small), sbox))
        local body, lbox, list, det = New(ctx, "HorizontalBox"), New(ctx, "SizeBox"), Scroll(ctx), Scroll(ctx)
        lbox:SetContent(list)
        local ls, ds = body:AddChildToHorizontalBox(lbox), body:AddChildToHorizontalBox(det)
        if S.wide then
            lbox:SetWidthOverride(LIST_W)
            pcall(function() ds:SetPadding({ Left = 20, Top = 0, Right = 0, Bottom = 0 }) end)
        else
            ls:SetSize(FILL)
            pcall(function() (S.view == "mod" and lbox or det):SetVisibility(COLLAPSED) end)
        end
        ds:SetSize(FILL)
        local slot = col:AddChildToVerticalBox(body)
        slot:SetSize(FILL)
        pcall(function() slot:SetPadding({ Left = 0, Top = 8, Right = 0, Bottom = 0 }) end)
        local foot = col:AddChildToVerticalBox(Text(ctx, (T("foot"):gsub("^F9", S.keyName or "F9")), 13, BEIGE, true, ctx.small))
        pcall(function() foot:SetPadding({ Left = 0, Top = 8, Right = 0, Bottom = 0 }) end)
        FillList(ctx, list)
        FillDetails(ctx, det)
        local cs = canvas:AddChildToCanvas(root)
        if mode == "game" then
            cs:SetAnchors({ Minimum = { X = 1 - GAME_WIDTH, Y = 0 }, Maximum = { X = 1, Y = 1 } })
            cs:SetOffsets({ Left = 0, Top = 0, Right = 0, Bottom = 0 })
        else                                                            -- a point anchor: offsets are position and size
            cs:SetAnchors({ Minimum = { X = 0.5, Y = 0.5 }, Maximum = { X = 0.5, Y = 0.5 } })
            cs:SetAlignment({ X = 0.5, Y = 0.5 })
            cs:SetOffsets({ Left = 0, Top = 0, Right = PANEL_W, Bottom = PANEL_H })
        end
        cs:SetZOrder(200)
    end)
    if not ok then
        Log("could not build the panel: " .. tostring(err))
        pcall(function() root:RemoveFromParent() end)
        S.actions, S.fields = {}, {}
        return false
    end
    S.open, S.mode, S.rootPath, S.pollAt, S.setInput, S.grab = true, mode, Kit.PathOf(root), 0, false, nil
    if S.folded or S.dx ~= 0 or S.dy ~= 0 then pcall(Layout) end        -- untouched panel: exactly the old slot
    Flag(mode == "game")
    -- input only after the panel exists, and only in game with the cursor off (in menus the game already has a UI mode)
    if mode == "game" then
        pcall(function()
            if pc.bShowMouseCursor then return end
            WBL():SetInputMode_GameAndUIEx(pc, nil, 0, false, false)
            pc.bShowMouseCursor = true
            S.setInput = true
            pc:SetIgnoreLookInput(true)                               -- the game does this in its own UI modes
            pcall(function() WBL():SetViewportMouseCaptureMode(pc, 0) end)
        end)
    end
    return true
end

local function Close(restore)
    local r = S.rootPath and Root()
    if r then pcall(function() r:RemoveFromParent() end) end
    Flag(false)
    local setInput = S.setInput
    S.open, S.rootPath, S.actions, S.fields, S.setInput, S.confirm = false, nil, {}, {}, false, nil
    if restore and setInput then RestoreInput()
    elseif setInput then pcall(function() Kit.PC():ResetIgnoreLookInput() end) end   -- Esc: the game owns input, but our look lock is ours to undo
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
    elseif a.k == "foldall" then
        S.folded = not S.folded
        Layout()
        pcall(function() local c = Root():GetContent():GetChildAt(0):GetChildAt(1):GetContent():GetChildAt(2)   -- the button's content: arrow box or text
            if S.foldText then c:SetText(FText(S.folded and "v" or "^")) else c:GetContent():SetRenderTransformAngle(ArrowAngle()) end end)
    elseif a.k == "view" then
        local old, hadConfirm = S.modName, S.confirm
        S.view, S.modName, S.confirm = "mod", a.mod, nil
        Mark(old, false); Mark(a.mod, true)
        Refill(hadConfirm == "all", true)
        Show()
    elseif a.k == "back" then
        S.view = "list"
        Show()
    elseif a.k == "fold" then S.collapsed[a.cat] = not S.collapsed[a.cat]; Refill(false, true, true)
    elseif a.k == "enable" then
        local m = FindMod(a.mod)
        if m and not Menu.SetEnabled(m.name, not m.on) then Log("could not write mods.txt") end
        S.mods = Menu.Discover()
        Refill(true, true, true)                                         -- the mod moves to the other group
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
        Refill(true, true, true)
    elseif a.k == "bool" and mod then
        if Menu.Write(mod, a.s, not a.s.value) then
            local row, tex = RowAt(a.row), SwitchTex(a.s.value)
            if row and tex then pcall(function() SwitchOf(row):SetBrushFromTexture(tex, false) end) end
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
        -- the panel must never stay invisible with the camera locked: F10 hid the HUD (and the panel with it), or the game
        -- took the cursor away (inventory closed, death, cutscene) -> close it and give input back
        local gone = false
        pcall(function()
            local pc, r = Kit.PC(), Root()
            gone = pc.ShowHUD == false or (S.setInput and not pc.bShowMouseCursor) or (r and not r:IsVisible())
        end)
        if gone then Close(true) return end
    end
    pcall(function()                                                     -- help of the hovered row, in the footer (col[3])
        local text
        for _, h in ipairs(S.helps or {}) do
            local row = RowAt(h.row)
            for i = 0, (row and row:GetChildrenCount() or 0) - 1 do
                if row:GetChildAt(i):IsHovered() then text = h.text break end
            end
            if text then break end
        end
        if text ~= S.helpShown then
            S.helpShown = text
            local foot = Root():GetContent():GetChildAt(3)
            foot:SetText(FText(text or (T("foot"):gsub("^F9", S.keyName or "F9"))))
            foot:SetColorAndOpacity({ SpecifiedColor = text and AMBER or BEIGE, ColorUseRule = 0 })
        end
    end)
    pcall(function()                                                     -- search: filter as you type
        local q = Low(Root():GetContent():GetChildAt(1):GetChildAt(1):GetContent():GetContent():GetText():ToString())
        q = q:gsub("^[ \t\r\n]+", ""):gsub("[ \t\r\n]+$", "")
        if q ~= S.query then
            S.query = q
            Refill(true, true, true)
            if q ~= "" and not S.wide then S.view = "list"; Show() end
        end
    end)
    local mod = FindMod(S.modName)
    for _, f in ipairs(mod and S.fields or {}) do
        pcall(function()
            local row = RowAt(f.row)
            local w = FieldOf(row)
            if w:HasKeyboardFocus() == true then f.typing = true return end
            if f.typing then
                f.typing = false
                local n = tonumber((w:GetText():ToString():gsub(",", ".")))
                if n and n == n then
                    local v = Menu.Clamp(f.s, n)
                    if v ~= f.s.value then Menu.Write(mod, f.s, v) end
                end
                w:SetText(FText(Lib.Format(f.s.value)))
                if f.ranged then SliderOf(row):SetValue(f.s.value); f.sv = nil end
            elseif f.ranged then
                -- no event from the slider (it is a plain engine widget): read it. While it moves the number follows; once it
                -- has stood still for one poll (released) the value is written, and the handle snaps to the step grid.
                local sl = SliderOf(row)
                local sv = sl:GetValue()
                if type(sv) ~= "number" then return end
                local eps = 1e-4 * math.max(1, math.abs(sv))              -- the slider keeps a float32
                if f.sv == nil then f.sv = sv                              -- first look: what the engine reports, not our double
                elseif math.abs(sv - f.sv) > eps then
                    f.sv, f.drag = sv, true
                    w:SetText(FText(Lib.Format(Menu.Clamp(f.s, sv))))
                elseif f.drag then
                    f.drag = false
                    local v = Menu.Clamp(f.s, sv)
                    if v ~= f.s.value then Menu.Write(mod, f.s, v) end
                    w:SetText(FText(Lib.Format(f.s.value)))
                    if math.abs(f.s.value - sv) > eps then sl:SetValue(f.s.value) end
                    f.sv = nil                                             -- re-read next poll
                end
            end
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
        pcall(function() found = Menu.IsOurButton(panel:GetChildAt(i).ButtonText:ToString()) end)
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
    if S.open then pcall(Drag) end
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
    M:Hook(CLICK, function(ctx)
        local w = ctx:get()
        local name = w:GetFullName()
        if S.actions[name] then S.queue[#S.queue + 1] = name
        else                                                 -- our two entry buttons; the hook must never throw (10 errors = off)
            local ok, text = pcall(function() return w.ButtonText:ToString() end)
            if ok and Menu.IsOurButton(text) then S.queue[#S.queue + 1] = OPEN end
        end
    end)
    M:Hook(MAIN_CONSTRUCT, function(ctx) InjectMain(ctx:get()) end)
    S.mainHook = #M.hooks
    M:Hook(TOGGLE_ESC, function() S.pauseTries = 6 end)
    local mainHook = S.mainHook
    M:OnWorld(function() Fresh(); S.mainHook = mainHook end)             -- old widgets are gone with the level: strings only
    -- the key callback runs outside the game thread: it only raises a flag
    -- the hotkey comes from Mods/MiseryMenu/key.txt (one key name, e.g. F8, INS, M); F9 when missing or unknown
    local keyName = "F9"
    pcall(function()
        local fh = io.open("ue4ss/Mods/MiseryMenu/key.txt", "r")
        if fh then
            local s = (fh:read("*l") or ""):gsub("[ \t\r\n]", ""):upper(); fh:close()
            if s ~= "" and Key[s] then keyName = s end
        end
    end)
    S.keyName = keyName
    pcall(function() RegisterKeyBind(opts.key or Key[keyName], function() S.toggle = true end) end)
    Flag(false)                                                         -- a flag left by a crash or a reload
    M:Every(0.05, "menu", Step)
    Log("ready: " .. keyName .. ", Esc menu and main menu button \"" .. T("button") .. "\"")
end

return Menu
