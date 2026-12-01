--!strict

--|| Services ||--
local ChangeHistoryService = game:GetService("ChangeHistoryService")
local Selection = game:GetService("Selection")

--|| Imports ||--
local Config = require(script.Parent.Parent.Config)
local Privacy = require(script.Parent.Privacy)
local ScriptTracker = require(script.Parent.ScriptTracker)
local Trove = require(script.Parent.Parent.Packages.Trove)

--|| Types ||--
export type Report = {
	Kind: string,
	Label: string,
	Wire: { [string]: any },
}

--|| Variables ||--
local ScriptClasses = table.freeze({ Script = true, LocalScript = true, ModuleScript = true })
local BuildAt = -math.huge
local Container : string? = nil

--|| Functions ||--
local function GetContainer(Target : Instance): string?
	local Current : Instance? = Target
	while Current and Current.Parent ~= game do
		Current = Current.Parent
	end

	return if Current then Current.Name else nil
end

local function ReadSelection(): boolean
	for _, Item in Selection:Get() do
		if Item:IsA("LuaSourceContainer") then
			continue
		end

		Container = GetContainer(Item)

		return true
	end

	return false
end

local function ScriptWire(Snapshot : ScriptTracker.Snapshot, Policy : Privacy.Policy): { [string]: any }
	return {
		name = if Policy.SendScriptNames then Snapshot.Name else nil,
		class = if ScriptClasses[Snapshot.Class] then Snapshot.Class else nil,
		path = if Policy.SendScriptNames and Policy.SendScriptPaths then Snapshot.Path else nil,
		line = if Policy.SendCursor then Snapshot.Line else nil,
		column = if Policy.SendCursor then Snapshot.Column else nil,
		total_lines = if Policy.SendCursor then Snapshot.TotalLines else nil,
		editing = Snapshot.Editing,
	}
end

local function Build(Policy : Privacy.Policy, Active : boolean): Report
	if ScriptTracker.UsingCommandBar() then
		return { Kind = "command_bar", Label = "Using the command bar", Wire = { kind = "command_bar", active = Active } }
	end

	local Snapshot = ScriptTracker.GetSnapshot()
	if Snapshot then
		local Verb = if Snapshot.Editing then "Editing" else "Viewing"

		return {
			Kind = "script",
			Label = `{Verb} {Snapshot.Name}`,
			Wire = { kind = "script", active = Active, script = ScriptWire(Snapshot, Policy) },
		}
	end

	if os.clock() - BuildAt < Config.BuildHold then
		return {
			Kind = "build",
			Label = if Container then `Building in {Container}` else "Building",
			Wire = { kind = "build", active = Active, container = Container },
		}
	end

	return { Kind = "studio", Label = "Working in Studio", Wire = { kind = "studio", active = Active } }
end

local function Start(GetPolicy : () -> Privacy.Policy, Sink : (Report : Report) -> ()): (Trove.Trove, () -> ())
	local Cleaner = Trove.new()
	local LastFlush = -math.huge
	local WasActive = false
	local Pending : thread? = nil
	local Decay : thread? = nil
	local Notify : (Active : boolean) -> ()

	local function Cancel(Thread : thread?)
		if Thread then
			pcall(task.cancel, Thread)
		end
	end

	local function Flush()
		Pending = nil
		LastFlush = os.clock()

		local Active = WasActive
		WasActive = false
		Sink(Build(GetPolicy(), Active))

		local NextChange = math.huge
		local Expiries = ScriptTracker.Expiries()
		table.insert(Expiries, BuildAt + Config.BuildHold)

		for _, At in Expiries do
			if At > LastFlush then
				NextChange = math.min(NextChange, At)
			end
		end

		Cancel(Decay)
		Decay = if NextChange < math.huge then task.delay(NextChange - LastFlush + 0.1, Notify, false) else nil
	end

	function Notify(Active : boolean)
		WasActive = WasActive or Active
		if Pending then
			return
		end

		local Wait = Config.CursorDebounce - (os.clock() - LastFlush)
		if Wait <= 0 then
			Flush()

			return
		end

		Pending = task.delay(Wait, Flush)
	end

	local function Built()
		BuildAt = os.clock()
		Notify(true)
	end

	Cleaner:Add(function()
		Cancel(Pending)
		Cancel(Decay)
	end)
	Cleaner:Add(ScriptTracker.Start(Notify))
	Cleaner:Connect(Selection.SelectionChanged, function()
		if ReadSelection() then
			Built()
		end
	end)
	Cleaner:Connect(ChangeHistoryService.OnRecordingFinished, function()
		if not ScriptTracker.GetSnapshot() then
			Built()
		end
	end)

	return Cleaner, function()
		Notify(false)
	end
end

return table.freeze({ Start = Start })
