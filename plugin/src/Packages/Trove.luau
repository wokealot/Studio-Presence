--!strict

--|| Types ||--
type Item = RBXScriptConnection | Instance | thread | { Destroy: (any) -> () } | () -> ()

export type Trove = {
	Add: <T>(self: Trove, Object: T) -> T,
	Connect: (self: Trove, Signal: RBXScriptSignal, Callback: (...any) -> ()) -> RBXScriptConnection,
	Clean: (self: Trove) -> (),
	Destroy: (self: Trove) -> (),
}

--|| Variables ||--
local Trove = {}
Trove.__index = Trove

--|| Functions ||--
local function Release(Object : Item)
	if typeof(Object) == "RBXScriptConnection" then
		Object:Disconnect()

		return
	end

	if typeof(Object) == "Instance" then
		Object:Destroy()

		return
	end

	if type(Object) == "thread" then
		pcall(task.cancel, Object)

		return
	end

	if type(Object) == "table" then
		Object:Destroy()

		return
	end

	Object()
end

function Trove.new(): Trove
	return setmetatable({ Items = {} :: { Item } }, Trove) :: any
end

function Trove:Add(Object : any): any
	table.insert(self.Items, Object)

	return Object
end

function Trove:Connect(Signal : RBXScriptSignal, Callback : (...any) -> ()): RBXScriptConnection
	return self:Add(Signal:Connect(Callback))
end

function Trove:Clean()
	local Items = self.Items
	self.Items = {}

	for Index = #Items, 1, -1 do
		Release(Items[Index])
	end
end

function Trove:Destroy()
	self:Clean()
end

return table.freeze({ new = Trove.new })
