--!strict

--|| Services ||--
local RunService = game:GetService("RunService")

--|| Imports ||--
local Root = script.Parent
local Config = require(Root.Config)
local Connection = require(Root.Modules.Connection)
local Settings = require(Root.Modules.Settings)
local SessionManager = require(Root.Modules.SessionManager)
local ActivityTracker = require(Root.Modules.ActivityTracker)
local ProjectTracker = require(Root.Modules.ProjectTracker)
local Panel = require(Root.Interface.Panel)
local Privacy = require(Root.Modules.Privacy)
local Trove = require(Root.Packages.Trove)

--|| Variables ||--
local Plugin = plugin
local Cleaner = Trove.new()

--|| Functions ||--
local function StartEditor()
	local Update : ((SessionManager.Status) -> ())? = nil
	local Refresh : (() -> ())? = nil

	local Sessions, Manager = SessionManager.Start(Plugin, function(Status : SessionManager.Status)
		if Update then
			Update(Status)
		end
	end, function()
		if Refresh then
			Refresh()
		end
	end)
	Cleaner:Add(Sessions)

	local Ok, Interface, UpdatePanel = pcall(Panel.Create, Plugin, {
		Pair = Manager.Pair,
		SetEnabled = Manager.SetEnabled,
		SetSharing = Manager.SetSharing,
		SetPrivacy = Manager.SetPrivacy,
		Reconnect = Manager.Reconnect,
	})
	if Ok then
		Cleaner:Add(Interface)
		Update = UpdatePanel
		Manager.Refresh()
	else
		warn(`[{Config.DisplayName}] The panel could not be created: {Interface}`)
	end

	local Activity, Notify = ActivityTracker.Start(Manager.GetPolicy, function(Report : ActivityTracker.Report)
		Manager.Submit(Report.Label, Report.Wire)
	end)
	Cleaner:Add(Activity)
	Refresh = Notify

	Cleaner:Add(ProjectTracker.Start(Manager.PlaceChanged))
end

local function StartPlaytest()
	local Token = Settings.Get(Plugin, "Token", nil)
	if type(Token) ~= "string" then
		return
	end

	local Policy = Privacy.FromWire(Settings.Get(Plugin, "Policy", nil))

	local Port = Settings.GetPort(Plugin)
	local Mode = if RunService:IsRunMode() then "run" else "play"
	local Running = true

	local function Report(Current : string?)
		local Place = ProjectTracker.GetPlace()
		Connection.Request(Port, "POST", "/v1/playtest", Token, {
			mode = Current,
			place = ProjectTracker.ToWire(Place, Policy.SendProject),
		})
	end

	Cleaner:Add(task.spawn(function()
		while Running do
			Report(Mode)
			task.wait(Config.HeartbeatSeconds)
		end
	end))
	Cleaner:Add(function()
		Running = false
		task.spawn(Report, nil)
	end)
end

if RunService:IsEdit() then
	StartEditor()
elseif RunService:IsServer() then
	StartPlaytest()
end

Plugin.Unloading:Connect(function()
	Cleaner:Destroy()
end)
