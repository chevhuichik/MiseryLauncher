-- Co-op messages from the host to guests, with no extra mod on either side.
--
-- Carrier: the game's client RPC BP_PlayerInventory.ClientStartCraftingListingTimer takes an FName; the host fills it
-- with "MK|mod|tag|payload" and the guest's hook reads it. The prefix "MK" keeps us apart from other frameworks that
-- use the same RPC with their own prefix. An FName holds 1023 characters, so payloads are split into items.
--   local Net = Kit.Net(M)
--   Net:OnClient("hit", function(payload) ... end)   -- guest side: runs in a guarded step, never inside the RPC
--   Net:ToClients("hit", "a;b;c")                     -- host side: ";"-separated items, packed to fit
--   Net:Poll()                                        -- call from one of the mod's steps
-- No engine handle is kept: the guests' controllers are looked up when there is something to send (4 times a second).
return function(Kit)
    local V = Kit.V
    local NET_RPC = "/Game/SurvivalGameKitV2/Components/BP_PlayerInventory.BP_PlayerInventory_C:ClientStartCraftingListingTimer"
    local NET_MAX = 900
    Kit.NET_MAX = NET_MAX
    function Kit.Net(M)
        local net = { mod = M.name, handlers = {}, inbox = {}, outbox = {}, sendAt = 0 }
        local prefix = "MK|" .. M.name .. "|"
        M:Hook(NET_RPC, function(ctx, recipe)
            local text = recipe:get():ToString()
            if text:sub(1, #prefix) ~= prefix or #net.inbox > 200 then return end
            if Kit.IsHost() then return end                        -- the host's own outgoing call can reach this hook too
            local tag, payload = text:sub(#prefix + 1):match("^([^|]+)|?(.*)$")
            if tag and net.handlers[tag] then net.inbox[#net.inbox + 1] = { tag, payload } end
        end)
        function net:OnClient(tag, fn) self.handlers[tag] = fn end
        function net:ToClients(tag, payload)
            if payload == nil or payload == "" then return end
            local q = self.outbox[tag] or {}
            self.outbox[tag] = q
            for item in tostring(payload):gmatch("[^;]+") do if #q < 400 then q[#q + 1] = item end end
        end
        local function Send(now)
            if next(net.outbox) == nil or now < net.sendAt then return end
            net.sendAt = now + 0.25
            local box = net.outbox; net.outbox = {}
            if not Kit.IsHost() then return end                    -- a guest has no one to send to
            local targets = {}
            for _, pc in ipairs(FindAllOf("BP_SGKController_C") or {}) do
                pcall(function()
                    if V(pc) and not pc:IsLocalController() and V(pc.BP_PlayerInventory) then targets[#targets + 1] = pc.BP_PlayerInventory end
                end)
            end
            if #targets == 0 then return end
            for tag, items in pairs(box) do
                local head, chunk = prefix .. tag .. "|", {}
                local function Flush()
                    if #chunk == 0 then return end
                    local name = FName(head .. table.concat(chunk, ";"))
                    for _, inv in ipairs(targets) do pcall(function() inv:ClientStartCraftingListingTimer(name, nil) end) end
                    chunk = {}
                end
                local size = #head
                for _, item in ipairs(items) do
                    if size + #item + 1 > NET_MAX then Flush(); size = #head end
                    chunk[#chunk + 1] = item; size = size + #item + 1
                end
                Flush()
            end
        end
        function net:Poll(now)
            now = now or os.clock()
            local inbox = self.inbox; self.inbox = {}
            for _, m in ipairs(inbox) do
                local ok, err = pcall(self.handlers[m[1]], m[2])
                if not ok then M.Log("net " .. m[1] .. " error: " .. tostring(err)) end
            end
            Send(now)
        end
        return net
    end
end
