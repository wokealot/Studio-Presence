-- Stand-ins for the parts of Roblox Studio the plugin modules use.
-- Time is virtual: Run(seconds) advances the clock and runs due threads.

Clock = 0
local Queue = {}
local Sequence = 0

local function Schedule(At, Thread, ...)
	Sequence += 1
	table.insert(Queue, { At = At, Sequence = Sequence, Thread = Thread, Args = table.pack(...) })
end

local function Resume(Thread, ...)
	if coroutine.status(Thread) ~= "suspended" then
		return
	end
	local Ok, Error = coroutine.resume(Thread, ...)
	if not Ok then
		error(debug.traceback(Thread, tostring(Error)), 0)
	end
end

task = {}
function task.spawn(F, ...)
	local Thread = if type(F) == "thread" then F else coroutine.create(F)
	Resume(Thread, ...)
	return Thread
end
function task.defer(F, ...)
	local Thread = if type(F) == "thread" then F else coroutine.create(F)
	Schedule(Clock, Thread, ...)
	return Thread
end
function task.delay(Seconds, F, ...)
	local Thread = if type(F) == "thread" then F else coroutine.create(F)
	Schedule(Clock + (Seconds or 0), Thread, ...)
	return Thread
end
function task.wait(Seconds)
	Schedule(Clock + (Seconds or 0), coroutine.running())
	coroutine.yield()
	return Seconds
end
function task.cancel(Thread)
	for Index = #Queue, 1, -1 do
		if Queue[Index].Thread == Thread then
			table.remove(Queue, Index)
		end
	end
	local Status = coroutine.status(Thread)
	if Status == "running" or Status == "normal" then
		error("cannot cancel a running thread")
	end
	if Status == "suspended" then
		coroutine.close(Thread)
	end
end

function Run(Seconds)
	local Until = Clock + Seconds
	while true do
		table.sort(Queue, function(A, B)
			if A.At == B.At then
				return A.Sequence < B.Sequence
			end
			return A.At < B.At
		end)
		local Next = Queue[1]
		if not Next or Next.At > Until then
			break
		end
		table.remove(Queue, 1)
		Clock = math.max(Clock, Next.At)
		Resume(Next.Thread, table.unpack(Next.Args, 1, Next.Args.n))
	end
	Clock = Until
end

function Signal()
	local S = { Handlers = {} }
	function S:Connect(F)
		local Owner = self
		local Connection = setmetatable({ Connected = true }, { __type = "RBXScriptConnection" })
		function Connection:Disconnect()
			self.Connected = false
			Owner.Handlers[self] = nil
		end
		self.Handlers[Connection] = F
		return Connection
	end
	function S:Fire(...)
		for _, F in self.Handlers do
			task.spawn(F, ...)
		end
	end
	function S:Count()
		local N = 0
		for _ in self.Handlers do
			N += 1
		end
		return N
	end
	return S
end

local Methods = {}
local InstanceMeta = { __type = "Instance" }

function InstanceMeta.__index(self, Key)
	local Props = rawget(self, "__Props")
	if Props[Key] ~= nil then
		return Props[Key]
	end
	if Methods[Key] then
		return Methods[Key]
	end
	return rawget(self, "__Children")[Key]
end

function InstanceMeta.__newindex(self, Key, Value)
	local Props = rawget(self, "__Props")
	local Old = Props[Key]
	if Key == "Parent" then
		if Old then
			rawget(Old, "__Children")[Props.Name] = nil
		end
		if Value then
			rawget(Value, "__Children")[Props.Name] = self
		end
	end
	Props[Key] = Value
	local Changed = rawget(self, "__Changed")[Key]
	if Changed and Old ~= Value then
		Changed:Fire()
	end
	if Key == "Parent" then
		Props.AncestryChanged:Fire(self, Value)
	end
end

function Instance(ClassName, Name, Parent, Extra)
	local Self = setmetatable({ __Props = { ClassName = ClassName, Name = Name, AncestryChanged = Signal() }, __Children = {}, __Changed = {} }, InstanceMeta)
	for Key, Value in Extra or {} do
		rawget(Self, "__Props")[Key] = Value
	end
	if Parent then
		Self.Parent = Parent
	end
	return Self
end

local ScriptClasses = { Script = true, LocalScript = true, ModuleScript = true }
function Methods:IsA(Name)
	return self.ClassName == Name or (Name == "LuaSourceContainer" and ScriptClasses[self.ClassName] == true)
end
function Methods:GetPropertyChangedSignal(Prop)
	local Changed = rawget(self, "__Changed")
	Changed[Prop] = Changed[Prop] or Signal()
	return Changed[Prop]
end
function Methods:GetFullName()
	local Parts = {}
	local Current = self
	while Current and Current ~= game do
		table.insert(Parts, 1, Current.Name)
		Current = Current.Parent
	end
	return table.concat(Parts, ".")
end
function Methods:Destroy()
	self.Parent = nil
end
function Methods:GetService(Name)
	return Services[Name]
end

function typeof(Value)
	local Meta = getmetatable(Value)
	if type(Meta) == "table" and Meta.__type then
		return Meta.__type
	end
	return type(Value)
end

game = Instance("DataModel", "Anime RPG", nil, { PlaceId = 0, GameId = 0 })
Workspace = Instance("Workspace", "Workspace", game)
ServerScriptService = Instance("ServerScriptService", "ServerScriptService", game)

HttpCount = 0
Services = {
	HttpService = {
		RequestAsync = function(_, Request)
			HttpCount += 1
			local Response = HttpOverride and HttpOverride(Request)
			if Response then
				return Response
			end
			local Status, Body = __http(Request.Method, Request.Url, __json_encode(Request.Headers or {}), Request.Body or "")
			if Status == 0 then
				error("HttpError: ConnectFail")
			end
			return { StatusCode = Status, Body = Body, Success = Status < 300 }
		end,
		JSONEncode = function(_, Value)
			return __json_encode(Value)
		end,
		JSONDecode = function(_, Text)
			return __json_decode(Text)
		end,
	},
	RunService = {
		IsEdit = function()
			return true
		end,
		IsServer = function()
			return true
		end,
		IsRunMode = function()
			return false
		end,
	},
	MarketplaceService = {
		GetProductInfo = function(_, Id)
			return { Name = "Anime RPG (published)", AssetId = Id }
		end,
	},
	StudioService = Instance("StudioService", "StudioService", nil, { ActiveScript = nil }),
	Selection = { Items = {}, SelectionChanged = Signal() },
	ChangeHistoryService = { OnRecordingFinished = Signal() },
	ScriptEditorService = {
		Documents = {},
		TextDocumentDidOpen = Signal(),
		TextDocumentDidClose = Signal(),
		TextDocumentDidChange = Signal(),
	},
}
function Services.Selection:Get()
	return table.clone(self.Items)
end
function Services.ScriptEditorService:FindScriptDocument(Source)
	return self.Documents[Source]
end

local DocumentMethods = {}
DocumentMethods.__index = DocumentMethods
DocumentMethods.__type = "Instance"
function DocumentMethods:GetSelection()
	return self.Cursor[1], self.Cursor[2], self.Cursor[1], self.Cursor[2]
end
function DocumentMethods:GetLineCount()
	return #self.Lines
end
function DocumentMethods:GetLine(Index)
	return self.Lines[Index] or ""
end
function DocumentMethods:IsCommandBar()
	return self.CommandBar
end
function DocumentMethods:GetScript()
	return self.Source
end

function Document(Source, Lines, CommandBar)
	return setmetatable({ Source = Source, Lines = Lines, Cursor = { 1, 1 }, CommandBar = CommandBar or false, SelectionChanged = Signal() }, DocumentMethods)
end

FakePlugin = { Store = {} }
function FakePlugin:GetSetting(Key)
	return self.Store[Key]
end
function FakePlugin:SetSetting(Key, Value)
	self.Store[Key] = Value
end

local ModuleEnv = setmetatable({ os = { clock = function()
	return Clock
end, time = os.time } }, { __index = _G })

PluginRoot = Instance("Folder", "StudioPresence")
for _, Path in __files do
	local Parent = PluginRoot
	local Parts = string.split(Path, "/")
	for Index = 1, #Parts - 1 do
		Parent = rawget(Parent, "__Children")[Parts[Index]] or Instance("Folder", Parts[Index], Parent)
	end
	local File = Parts[#Parts]
	local Name = string.gsub(string.gsub(File, "%.luau$", ""), "%.server$", "")
	Instance(if string.find(File, "%.server%.luau$") then "Script" else "ModuleScript", Name, Parent, { __Path = Path })
end

local Loaded = {}
function require(Module)
	if Loaded[Module] ~= nil then
		return Loaded[Module]
	end
	local Path = Module.__Path
	assert(Path, `require of a non-module {tostring(Module and Module.Name)}`)
	local Env = setmetatable({ script = Module }, { __index = ModuleEnv })
	local Result = __load(__read_file(Path), Path, Env)()
	Loaded[Module] = Result
	return Result
end

function Expect(Condition, Message)
	if not Condition then
		error(`expectation failed: {Message}`, 2)
	end
	print(`ok - {Message}`)
end
