--!strict

local Config = require(script.Parent.Parent.Config)
local Connection = require(script.Parent.Connection)
local Privacy = require(script.Parent.Privacy)
local ProjectTracker = require(script.Parent.ProjectTracker)
local Settings = require(script.Parent.Settings)
local Trove = require(script.Parent.Parent.Packages.Trove)

export type Status = {
	Companion: string,
	Message: string,
	Discord: string?,
	Activity: string,
	Enabled: boolean,
	Sharing: boolean?,
	PrivacyMode: boolean?,
	Paired: boolean,
	Port: number,
}

export type Manager = {
	Submit: (Label : string, Wire : { [string]: any }) -> (),
	PlaceChanged: () -> (),
	Pair: (Code : string, Port : number?) -> (),
	SetEnabled: (Enabled : boolean) -> (),
	SetSharing: (Sharing : boolean) -> (),
	SetPrivacy: (PrivacyMode : boolean) -> (),
	Reconnect: () -> (),
	Refresh: () -> (),
	GetPolicy: () -> Privacy.Policy,
}

local function Start(Plugin : Plugin, OnStatus : (Status : Status) -> (), Rebuild : () -> ()): (Trove.Trove, Manager)
	local Cleaner = Trove.new()
	local Running = true
	local Sleeper : thread? = nil

	local InstalledToken = if #Config.InstalledToken == 64 then Config.InstalledToken else nil
	local Token, Port = Settings.GetConnection(Plugin)
	local Enabled : boolean = Settings.Get(Plugin, "Enabled", true)
	local Policy = Privacy.FromWire(Settings.Get(Plugin, "Policy", nil))

	local SessionId : string? = nil
	local Heartbeat = Config.HeartbeatSeconds
	local LastContact = -math.huge
	local Backoff = Config.RetryMin
	local Incompatible = false
	local Sync : { [string]: any }? = nil

	local ActivityWire : { [string]: any } = { kind = "studio" }
	local ActivityLabel = "Working in Studio"
	local Dirty = true
	local PendingActive = false
	local RetryActivityAt = -math.huge
	local LastActivityAt = -math.huge
	local LastActivityLabel : string? = nil
	local PlaceDirty = true
	local PendingPair : string? = nil
	local PendingSettings : { [string]: any }? = nil
	local RetrySettingsAt = -math.huge

	local Status : Status = {
		Companion = "Connecting",
		Message = "",
		Activity = ActivityLabel,
		Enabled = Enabled,
		Paired = Token ~= nil,
		Port = Port,
	}

	local LastPublished : Status? = nil
	local function PublishStatus(Force : boolean?)
		local Previous = LastPublished
		if not Force and Previous
			and Previous.Companion == Status.Companion
			and Previous.Message == Status.Message
			and Previous.Discord == Status.Discord
			and Previous.Activity == Status.Activity
			and Previous.Enabled == Status.Enabled
			and Previous.Sharing == Status.Sharing
			and Previous.PrivacyMode == Status.PrivacyMode
			and Previous.Paired == Status.Paired
			and Previous.Port == Status.Port then
			return
		end
		LastPublished = table.clone(Status)
		OnStatus(table.clone(Status))
	end

	local function Emit(Companion : string, Message : string)
		Status.Companion = Companion
		Status.Message = Message
		Status.Activity = ActivityLabel
		Status.Enabled = Enabled
		Status.Paired = Token ~= nil
		Status.Port = Port
		Status.Discord = if Sync then (if Sync.discord_connected then "Connected" else "Not connected") else nil
		Status.Sharing = if Sync then Sync.enabled and not Sync.paused else nil
		Status.PrivacyMode = if Sync then Sync.privacy_mode else nil
		PublishStatus()
	end

	local function Wake()
		local Thread = Sleeper
		if not Thread then
			return
		end

		Sleeper = nil
		task.defer(Thread)
	end

	local function Sleep(Seconds : number)
		Sleeper = coroutine.running()
		if Seconds == math.huge then
			coroutine.yield()

			return
		end

		local Timer = task.delay(Seconds, Wake)
		coroutine.yield()
		pcall(task.cancel, Timer)
	end

	local function Forget(Message : string)
		Token = nil
		SessionId = nil
		Settings.Set(Plugin, "Token", nil)
		Emit("Unpaired", Message)
	end

	local function ApplySync(Body : { [string]: any })
		local NewSync = Body.sync
		if type(NewSync) ~= "table" then
			return
		end

		Sync = NewSync

		local NewPolicy = Privacy.FromWire(NewSync.policy)
		local Changed = NewPolicy.SendProject ~= Policy.SendProject
			or NewPolicy.SendScriptNames ~= Policy.SendScriptNames
			or NewPolicy.SendScriptPaths ~= Policy.SendScriptPaths
			or NewPolicy.SendCursor ~= Policy.SendCursor
		if not Changed then
			return
		end

		Policy = NewPolicy
		Settings.Set(Plugin, "Policy", NewSync.policy)
		PlaceDirty = true
		Rebuild()
	end

	local function Offline(Result : Connection.Result): number
		SessionId = nil
		local Message = if Result.Reached then Result.Message else "The desktop app is not running."
		Emit("Offline", Message)

		local Wait = Backoff
		Backoff = math.min(Backoff * 2, Config.RetryMax)

		return Wait
	end

	local function Send(Path : string, Payload : { [string]: any }): (Connection.Result, number?)
		local Result = Connection.Request(Port, "POST", Path, Token, Payload)
		if not Result.Reached then
			return Result, Offline(Result)
		end

		if Result.Status == 401 then
			if InstalledToken and Token ~= InstalledToken then
				Token = InstalledToken
				SessionId = nil
				Port = tonumber(Config.InstalledPort) or Config.DefaultPort
				Settings.Set(Plugin, "Token", nil)

				return Result, 0
			end

			Forget("Pairing was reset in the desktop app. Pair again.")

			return Result, math.huge
		end

		if Result.Status == 404 and Result.Body.error == "unknown_session" then
			SessionId = nil

			return Result, 0
		end

		return Result, nil
	end

	local function Pair(Code : string): number
		PendingPair = nil

		local Result = Connection.Request(Port, "POST", "/v1/pair", nil, { code = Code })
		if not Result.Reached then
			Emit("Unpaired", "The desktop app is not running.")

			return math.huge
		end

		if Result.Status ~= 200 or type(Result.Body.token) ~= "string" then
			Emit("Unpaired", if Result.Message ~= "" then Result.Message else "Pairing failed.")

			return math.huge
		end

		Token = Result.Body.token
		Settings.Set(Plugin, "Token", Token)
		SessionId = nil
		Incompatible = false
		Backoff = Config.RetryMin

		return 0
	end

	local function Connect(): number
		Emit("Connecting", "")

		local Place = ProjectTracker.ToWire(ProjectTracker.GetPlace(), Policy.SendProject)
		local Result, Wait = Send("/v1/session/connect", {
			protocol = Config.Protocol,
			plugin_version = Config.Version,
			place = Place,
			activity = ActivityWire,
		})
		if Wait then
			return Wait
		end

		if Result.Status == 426 then
			Incompatible = true
			Emit("Incompatible", Result.Message)

			return math.huge
		end

		if Result.Status ~= 200 or type(Result.Body.session_id) ~= "string" then
			return Offline(Result)
		end

		SessionId = Result.Body.session_id
		Heartbeat = math.clamp(tonumber(Result.Body.heartbeat_seconds) or Config.HeartbeatSeconds, 5, 60)
		LastContact = os.clock()
		Backoff = Config.RetryMin
		Dirty = true
		PlaceDirty = true
		ApplySync(Result.Body)
		Emit("Connected", "")

		return 0
	end

	local function RequeueSettings(Payload : { [string]: any })
		-- A newer click can arrive while RequestAsync yields. Never overwrite it
		-- with the older values from the failed request.
		for Key, Value in PendingSettings or {} do
			Payload[Key] = Value
		end
		PendingSettings = Payload
	end

	local function PushSettings(): number
		local Payload = PendingSettings :: { [string]: any }
		PendingSettings = nil

		local Result, Wait = Send("/v1/settings", Payload)
		if Wait then
			if Token and Wait < math.huge then
				RequeueSettings(Payload)
			end
			return Wait
		end

		if Result.Status == 429 or Result.Status >= 500 then
			RequeueSettings(Payload)
			local Delay = if Result.Status == 429 then 0.25 else Config.RetryMin
			RetrySettingsAt = os.clock() + Delay
			return Delay
		end

		RetrySettingsAt = -math.huge
		if Result.Status ~= 200 then
			Emit("Connected", Result.Message)

			return 0
		end

		ApplySync(Result.Body)
		Emit("Connected", "")

		return 0
	end

	local function ActivityDue(): number
		if PlaceDirty or ActivityLabel ~= LastActivityLabel then
			return RetryActivityAt
		end

		return math.max(RetryActivityAt, LastActivityAt + Config.CursorSendInterval)
	end

	local function PushActivity(): number
		Dirty = false

		local Active = PendingActive
		PendingActive = false
		local Activity = table.clone(ActivityWire)
		Activity.active = Active
		local Payload : { [string]: any } = { session_id = SessionId, activity = Activity }
		local IncludePlace = PlaceDirty
		PlaceDirty = false
		if IncludePlace then
			Payload.place = ProjectTracker.ToWire(ProjectTracker.GetPlace(), Policy.SendProject)
		end

		LastActivityAt = os.clock()
		LastActivityLabel = ActivityLabel
		local Result, Wait = Send("/v1/session/activity", Payload)
		if Wait then
			Dirty = true
			PendingActive = PendingActive or Active
			PlaceDirty = PlaceDirty or IncludePlace

			return Wait
		end
		if Result.Status == 429 or Result.Status >= 500 then
			Dirty = true
			PendingActive = PendingActive or Active
			PlaceDirty = PlaceDirty or IncludePlace
			local Delay = if Result.Status == 429 then 0.25 else Config.RetryMin
			RetryActivityAt = os.clock() + Delay

			return Delay
		end

		RetryActivityAt = -math.huge
		if Result.Status ~= 200 then
			Emit("Connected", Result.Message)

			return 0
		end

		LastContact = os.clock()
		ApplySync(Result.Body)
		Emit("Connected", "")

		return 0
	end

	local function PushHeartbeat(): number
		local Result, Wait = Send("/v1/session/heartbeat", { session_id = SessionId })
		if Wait then
			return Wait
		end

		if Result.Status == 429 or Result.Status >= 500 then
			return Config.RetryMin
		end

		if Result.Status ~= 200 then
			return Offline(Result)
		end

		LastContact = os.clock()
		ApplySync(Result.Body)
		Emit("Connected", "")

		return Heartbeat
	end

	local function Disconnect()
		local Id = SessionId
		SessionId = nil
		if not Id or not Token then
			return
		end

		Connection.Request(Port, "POST", "/v1/session/disconnect", Token, { session_id = Id })
	end

	local function Step(): number
		if PendingPair then
			return Pair(PendingPair)
		end

		if not Enabled then
			Disconnect()
			Emit("Disabled", "")

			return math.huge
		end

		if not Token then
			Emit("Unpaired", Status.Message)

			return math.huge
		end

		if Incompatible then
			return math.huge
		end

		if not SessionId then
			return Connect()
		end

		local SettingsDelay = if PendingSettings then RetrySettingsAt - os.clock() else math.huge
		if SettingsDelay <= 0 then
			return PushSettings()
		end

		if Dirty then
			local Delay = ActivityDue() - os.clock()
			if Delay > 0 then
				return math.min(Delay, SettingsDelay)
			end

			return PushActivity()
		end

		local Due = LastContact + Heartbeat - os.clock()
		if Due > 0 then
			return math.min(Due, SettingsDelay)
		end

		return math.min(PushHeartbeat(), SettingsDelay)
	end

	Cleaner:Add(task.spawn(function()
		while Running do
			local Wait = Step()
			local Now = os.clock()
			local Busy = PendingPair ~= nil or (SessionId ~= nil and ((PendingSettings ~= nil and Now >= RetrySettingsAt) or (Dirty and Now >= ActivityDue())))
			if Wait > 0 and Running and not Busy then
				Sleep(Wait)
			end
		end
	end))

	Cleaner:Add(function()
		Running = false

		local Id, Current = SessionId, Token
		if Id and Current then
			task.spawn(Connection.Request, Port, "POST", "/v1/session/disconnect", Current, { session_id = Id })
		end
	end)

	local Manager : Manager = {
		Submit = function(Label : string, Wire : { [string]: any })
			ActivityLabel = Label
			ActivityWire = Wire
			PendingActive = PendingActive or Wire.active == true
			Dirty = true
			Status.Activity = Label
			PublishStatus()
			Wake()
		end,
		PlaceChanged = function()
			PlaceDirty = true
			Dirty = true
			Wake()
		end,
		Pair = function(Code : string, NewPort : number?)
			if NewPort and NewPort ~= Port then
				Port = NewPort
				Settings.Set(Plugin, "Port", NewPort)
			end

			PendingPair = Code
			Wake()
		end,
		SetEnabled = function(Value : boolean)
			Enabled = Value
			Settings.Set(Plugin, "Enabled", Value)
			Wake()
		end,
		SetSharing = function(Value : boolean)
			PendingSettings = PendingSettings or {}
			;(PendingSettings :: { [string]: any }).enabled = Value
			Wake()
		end,
		SetPrivacy = function(Value : boolean)
			PendingSettings = PendingSettings or {}
			;(PendingSettings :: { [string]: any }).privacy_mode = Value
			Wake()
		end,
		Reconnect = function()
			local CurrentToken, CurrentPort = Settings.GetConnection(Plugin)
			if Token ~= CurrentToken or Port ~= CurrentPort then
				SessionId = nil
			end

			Token, Port = CurrentToken, CurrentPort
			Incompatible = false
			Backoff = Config.RetryMin
			RetryActivityAt = -math.huge
			LastActivityAt = -math.huge
			Dirty = true
			Wake()
		end,
		Refresh = function()
			PublishStatus(true)
		end,
		GetPolicy = function(): Privacy.Policy
			return Policy
		end,
	}

	return Cleaner, Manager
end

return table.freeze({ Start = Start })
