-- Focused regression tests use Studio mocks without a companion process.
local Connection = require(PluginRoot.Modules.Connection)
local ScriptTracker = require(PluginRoot.Modules.ScriptTracker)

HttpOverride = function(Request)
	Expect(string.find(Request.Url, "http://localhost:", 1, true) == 1, "Studio uses the hostname accepted by newer Studio builds")
	return { StatusCode = 200, Body = "{}", Success = true }
end
Expect(Connection.Request(PORT, "GET", "/v1/health", nil, nil).Reached, "local connection succeeds")
HttpOverride = nil

local Source = Instance("ModuleScript", "CursorTest", ServerScriptService)
local Doc = Document(Source, { "abcdef", "abcdef" })
local Editor = game:GetService("ScriptEditorService")
Editor.Documents[Source] = Doc
local GetLine = Doc.GetLine
local Reads = 0
Doc.GetLine = function(Self, Index)
	Reads += 1
	return GetLine(Self, Index)
end
game:GetService("StudioService").ActiveScript = Source
local Tracker = ScriptTracker.Start(function() end)
Doc.Cursor = { 1, 4 }
Run(0.2)
Expect(ScriptTracker.GetSnapshot().Column == 4, "poll detects movement without a selection signal")
local Before = Reads
Run(2)
Expect(Reads == Before, "stationary cursor polls do not fetch the same source line again")
Doc.Cursor = { 2, 3 }
Doc.SelectionChanged:Fire(2, 3, 2, 3)
Expect(ScriptTracker.GetSnapshot().Line == 2 and ScriptTracker.GetSnapshot().Column == 3, "selection signal updates cursor immediately")

-- Byte position is unchanged, but a text edit changes the Unicode column.
Doc.Lines[2] = "éabcd"
Editor.TextDocumentDidChange:Fire(Doc, {})
Run(0.2)
Expect(ScriptTracker.GetSnapshot().Column == 2, "text edits invalidate cached UTF-8 cursor conversion")

local Fail = true
Doc.GetLine = function(Self, Index)
	if Fail then
		error("transient Studio document failure")
	end
	return GetLine(Self, Index)
end
Doc.Cursor = { 2, 4 }
Doc.SelectionChanged:Fire(2, 4, 2, 4)
Fail = false
Run(0.2)
Expect(ScriptTracker.GetSnapshot().Column == 3, "temporarily failed conversions are retried")
Tracker:Destroy()
local Finished = Reads
Run(1)
Expect(Reads == Finished and Editor.TextDocumentDidChange:Count() == 0, "unload releases cursor tracking")

local SessionManager = require(PluginRoot.Modules.SessionManager)
FakePlugin:SetSetting("StudioPresence.Token", string.rep("a", 64))
FakePlugin:SetSetting("StudioPresence.Port", PORT)
local Status
local StatusUpdates = 0
local ActivityRequests = 0
local Attempts = 0
local CommittedPrivacy = false
local CommittedSharing = true
local SentPayload
HttpOverride = function(Request)
	if string.find(Request.Url, "/v1/session/activity", 1, true) then
		ActivityRequests += 1
	end
	if string.find(Request.Url, "/v1/settings", 1, true) then
		Attempts += 1
		SentPayload = __json_decode(Request.Body)
		if Attempts == 1 then
			return { StatusCode = 429, Body = "{}", Success = false }
		end
		if Attempts == 3 then
			task.wait(0.1)
			return { StatusCode = 503, Body = "{}", Success = false }
		end
		if SentPayload.privacy_mode ~= nil then
			CommittedPrivacy = SentPayload.privacy_mode
		end
		if SentPayload.enabled ~= nil then
			CommittedSharing = SentPayload.enabled
		end
	end
	local Sync = { enabled = CommittedSharing, privacy_mode = CommittedPrivacy, policy = {}, discord_connected = false }
	return { StatusCode = 200, Body = __json_encode({ session_id = "test-session", heartbeat_seconds = 15, sync = Sync }), Success = true }
end
local Sessions, Manager = SessionManager.Start(FakePlugin, function(Value)
	Status = Value
	StatusUpdates += 1
end, function() end)
Run(1)
Expect(Status.Companion == "Connected", "mock session starts connected")
Manager.SetPrivacy(true)
Run(0.1)
Expect(Attempts == 1, "rate-limited setting does not immediately spin and retry")
Run(1)
Expect(Attempts == 2 and Status.PrivacyMode == true, "rate-limited privacy setting is retried and confirmed")
Manager.SetPrivacy(false)
Run(0.05)
Manager.SetPrivacy(true)
Manager.SetSharing(false)
Run(1)
Expect(Attempts == 4 and SentPayload.privacy_mode == true and SentPayload.enabled == false, "a newer click wins over a failed in-flight request")
Expect(Status.PrivacyMode == true and Status.Sharing == false, "combined settings are confirmed by the companion")
Manager.Submit("Viewing CursorTest", { kind = "script", active = true, script = { line = 1 } })
Run(0.3)
local BeforeStatus = StatusUpdates
local BeforeActivity = ActivityRequests
for Index = 2, 41 do
	Manager.Submit("Viewing CursorTest", { kind = "script", active = true, script = { line = Index } })
	Run(0.05)
end
Run(0.3)
Expect(ActivityRequests > BeforeActivity, "cursor movement still sends activity to the companion")
Expect(StatusUpdates == BeforeStatus, "cursor-only activity does not redraw unchanged plugin status")
Manager.Refresh()
Expect(StatusUpdates == BeforeStatus + 1, "explicit refresh still redraws the panel")

Sessions:Destroy()
Run(1)
HttpOverride = nil
