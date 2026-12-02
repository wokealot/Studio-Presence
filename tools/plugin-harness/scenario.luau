-- End-to-end scenario: pairs with a real companion and acts like a developer.
-- The shell script checks what reached Discord; this checks the plugin's side.

local Modules = PluginRoot.Modules
local SessionManager = require(Modules.SessionManager)
local ActivityTracker = require(Modules.ActivityTracker)
local ProjectTracker = require(Modules.ProjectTracker)
local ScriptTracker = require(Modules.ScriptTracker)

local Statuses = {}
local function Last()
	return Statuses[#Statuses]
end

FakePlugin:SetSetting("StudioPresence.Port", PORT)
game.PlaceId = 1234567
game.GameId = 7654321

local Refresh
local Sessions, Manager = SessionManager.Start(FakePlugin, function(Status)
	table.insert(Statuses, Status)
end, function()
	if Refresh then
		Refresh()
	end
end)
local Activity, Notify = ActivityTracker.Start(Manager.GetPolicy, function(Report)
	Manager.Submit(Report.Label, Report.Wire)
end)
Refresh = Notify
local Project = ProjectTracker.Start(Manager.PlaceChanged)
Manager.Refresh()
Run(1)
Expect(Last().Companion == "Unpaired", "starts unpaired and does not contact the app")

Manager.Pair("000000")
Run(1)
Expect(Last().Companion == "Unpaired" and Last().Message ~= "", `a wrong code is reported: {Last().Message}`)

Manager.Pair(PAIR_CODE)
Run(1)
Expect(Last().Companion == "Connected", "pairs and connects")
Expect(type(FakePlugin:GetSetting("StudioPresence.Token")) == "string", "stores the token in plugin settings")
Expect(Last().Discord ~= nil, "learns the Discord status from the app")

local Reopened = false
HttpOverride = function(Request)
	if string.find(Request.Url, "/v1/session/connect", 1, true) then
		Reopened = true
	end
	return nil
end
Manager.Reconnect()
Run(1)
HttpOverride = nil
Expect(not Reopened and Last().Companion == "Connected", "refreshing a connected session preserves its ID")

local SentActive
HttpOverride = function(Request)
	if string.find(Request.Url, "/v1/session/activity", 1, true) then
		SentActive = __json_decode(Request.Body).activity.active
	end
	return nil
end
Manager.Submit("Working in Studio", { kind = "studio", active = true })
Manager.Submit("Working in Studio", { kind = "studio", active = false })
Run(0.2)
HttpOverride = nil
Expect(SentActive == true, "a passive refresh does not erase pending user activity")

local Services = game:GetService("ServerScriptService")
local Folder = Instance("Folder", "Services", Services)
local Combat = Instance("ModuleScript", "CombatService", Folder)
local Lines = {}
for Index = 1, 240 do
	Lines[Index] = `local Line{Index} = {Index} -- a comment long enough for column 24`
end
Lines[10] = "local 名前 = \"日本\" -- unicode"
local Doc = Document(Combat, Lines)
local Editor = game:GetService("ScriptEditorService")
Editor.Documents[Combat] = Doc

game:GetService("StudioService").ActiveScript = Combat
Run(2)
Expect(string.find(Last().Activity, "Viewing CombatService") ~= nil, `opening a script shows viewing: {Last().Activity}`)

local Before = HttpCount
for Line = 100, 148 do
	Doc.Cursor = { Line, 24 }
	Doc.SelectionChanged:Fire(Line, 24, Line, 24)
	Run(0.05)
end
Run(2)
local ReadSelection = Doc.GetSelection
Doc.GetSelection = function()
	error("selection temporarily unavailable")
end
local ReportsBefore = HttpCount
Run(0.2)
local Snapshot = ScriptTracker.GetSnapshot()
Expect(Snapshot.Line == 148 and Snapshot.Column == 24, "a failed poll retains the last valid cursor")
Expect(HttpCount == ReportsBefore, "a failed poll sends no replacement activity")
Doc.GetSelection = ReadSelection

local Burst = HttpCount - Before
Expect(Burst >= 20 and Burst <= 49, `49 cursor moves over 2.5s became {Burst} requests`)

RealSleep(20.1)
Editor.TextDocumentDidChange:Fire(Doc, {})
Run(2)
Expect(string.find(Last().Activity, "Editing CombatService") ~= nil, `typing switches to editing: {Last().Activity}`)

Doc.Cursor = { 10, 14 }
Doc.SelectionChanged:Fire(10, 14, 10, 14)
Run(2)
RealSleep(4.5)
Doc.Cursor = { 148, 24 }
Doc.SelectionChanged:Fire(148, 24, 148, 24)
Run(2)
RealSleep(4.5)

Combat.Name = "CombatController"
Run(2)
Expect(string.find(Last().Activity, "CombatController") ~= nil, "a rename is picked up")
Combat.Name = "CombatService"
Run(2)

RealSleep(20.1)
print("MARK privacy-on")
Manager.SetPrivacy(true)
Run(2)
Expect(Last().PrivacyMode == true, "privacy mode toggled from Studio is confirmed by the app")
RealSleep(0.25)
Doc.Cursor = { 150, 1 }
Doc.SelectionChanged:Fire(150, 1, 150, 1)
Run(2)
print("MARK privacy-off")
Manager.SetPrivacy(false)
Run(2)
Expect(Last().PrivacyMode == false, "privacy mode turned back off")

game:GetService("StudioService").ActiveScript = nil
local Part = Instance("Part", "Baseplate", Workspace)
game:GetService("Selection").Items = { Part }
game:GetService("Selection").SelectionChanged:Fire()
Run(2)
Expect(Last().Activity == "Building in Workspace", `selecting a part shows building: {Last().Activity}`)

game:GetService("StudioService").ActiveScript = Combat
Run(1)
Combat.Parent = nil
Run(2)
Expect(string.find(Last().Activity, "CombatService") == nil, `deleting the open script drops it: {Last().Activity}`)

local Bar = Document(nil, { "" }, true)
Editor.TextDocumentDidChange:Fire(Bar, {})
Run(2)
Expect(Last().Activity == "Using the command bar", "command bar use is detected")

local Inventory = Instance("ModuleScript", "Inventory", Folder)
local InventoryDoc = Document(Inventory, Lines)
Editor.Documents[Inventory] = InventoryDoc
game:GetService("StudioService").ActiveScript = Inventory
Run(0.2)
Expect(Last().Activity == "Viewing Inventory", "switching to a script immediately clears command bar activity")
game:GetService("StudioService").ActiveScript = nil

local RejectedAt
local RetriedAt
HttpOverride = function(Request)
	if not string.find(Request.Url, "/v1/session/heartbeat", 1, true) then
		return nil
	end
	if not RejectedAt then
		RejectedAt = os.clock()
		return { StatusCode = 429, Body = "{}", Success = false }
	end
	RetriedAt = RetriedAt or os.clock()
	return nil
end
Run(200)
HttpOverride = nil
Expect(RetriedAt and RetriedAt - RejectedAt < 2, "a rejected heartbeat retries before the normal interval")
Expect(Last().Activity == "Working in Studio", `activity decays to the generic state when idle: {Last().Activity}`)
Expect(Last().Companion == "Connected", "heartbeats keep the session alive over 200 seconds")

Manager.SetEnabled(false)
Run(1)
Expect(Last().Companion == "Disabled", "turning the integration off disconnects")
Manager.SetEnabled(true)
Run(1)
Expect(Last().Companion == "Connected", "turning it back on reconnects")

Activity:Destroy()
Project:Destroy()
Sessions:Destroy()
Run(1)
Expect(Editor.TextDocumentDidChange:Count() == 0, "every editor connection is released on unload")
Expect(game:GetService("Selection").SelectionChanged:Count() == 0, "selection connection is released on unload")
