--!strict

local ScriptEditorService = game:GetService("ScriptEditorService")
local StudioService = game:GetService("StudioService")

local Config = require(script.Parent.Parent.Config)
local Trove = require(script.Parent.Parent.Packages.Trove)

export type Snapshot = {
	Name: string,
	Class: string,
	Path: string,
	Line: number?,
	Column: number?,
	TotalLines: number?,
	Editing: boolean,
}

local ActiveScript : LuaSourceContainer? = nil
local ActiveDocument : ScriptDocument? = nil
local Line : number? = nil
local Column : number? = nil
local RawCharacter : number? = nil
local EditedAt = -math.huge
local CommandBarAt = -math.huge

local function FindDocument(Source : LuaSourceContainer): ScriptDocument?
	local Ok, Document = pcall(ScriptEditorService.FindScriptDocument, ScriptEditorService, Source)
	if not Ok or typeof(Document) ~= "Instance" then
		return nil
	end

	return Document
end

local function IsCommandBar(Document : ScriptDocument): boolean
	local Ok, Result = pcall(Document.IsCommandBar, Document)

	return Ok and Result == true
end

local function ToColumn(Document : ScriptDocument, CursorLine : number, Character : number): number?
	local Ok, Text = pcall(Document.GetLine, Document, CursorLine)
	if not Ok or type(Text) ~= "string" then
		return nil
	end

	local Length = utf8.len(string.sub(Text, 1, math.max(Character - 1, 0)))
	if not Length then
		return nil
	end

	return Length + 1
end

local function SetCursor(Document : ScriptDocument, CursorLine : number, Character : number)
	-- The fallback poll still detects missed signals, but identical selections do
	-- not need another Studio API call or UTF-8 conversion.
	if Line == CursorLine and RawCharacter == Character then
		return
	end

	local Converted = ToColumn(Document, CursorLine, Character)
	Line = CursorLine
	Column = Converted or Character
	RawCharacter = if Converted then Character else nil
end

local function ReadCursor(Document : ScriptDocument)
	local Ok, CursorLine, Character = pcall(Document.GetSelection, Document)
	if not Ok or type(CursorLine) ~= "number" or type(Character) ~= "number" or CursorLine < 1 or Character < 1 then
		return
	end

	SetCursor(Document, CursorLine, Character)
end

local function GetSnapshot(): Snapshot?
	local Source = ActiveScript
	if not Source or not Source.Parent then
		return nil
	end

	local TotalLines : number? = nil
	local Document = ActiveDocument
	if Document then
		local Ok, Count = pcall(Document.GetLineCount, Document)
		TotalLines = if Ok and type(Count) == "number" then Count else nil
	end

	return {
		Name = Source.Name,
		Class = Source.ClassName,
		Path = Source:GetFullName(),
		Line = Line,
		Column = Column,
		TotalLines = TotalLines,
		Editing = os.clock() - EditedAt < Config.EditingHold,
	}
end

local function UsingCommandBar(): boolean
	return os.clock() - CommandBarAt < Config.CommandBarHold
end

local function Expiries(): { number }
	return { EditedAt + Config.EditingHold, CommandBarAt + Config.CommandBarHold }
end

local function Start(OnChanged : (Active : boolean) -> ()): Trove.Trove
	local Cleaner = Trove.new()
	local Bound = Trove.new()

	local function Bind()
		Bound:Clean()
		Line, Column, RawCharacter = nil, nil, nil
		EditedAt = -math.huge

		local Source = StudioService.ActiveScript
		local Current = if Source and Source:IsA("LuaSourceContainer") then Source else nil
		if Current and Current ~= ActiveScript then
			CommandBarAt = -math.huge
		end
		ActiveScript = Current
		ActiveDocument = if ActiveScript then FindDocument(ActiveScript) else nil

		local Tracked = ActiveScript
		if Tracked then
			Bound:Connect(Tracked:GetPropertyChangedSignal("Name"), function()
				OnChanged(false)
			end)
			Bound:Connect(Tracked.AncestryChanged, function()
				OnChanged(false)
			end)
		end

		local Document = ActiveDocument
		if Document then
			ReadCursor(Document)
			Bound:Connect(Document.SelectionChanged, function(CursorLine : number, Character : number)
				if ActiveDocument ~= Document or CursorLine < 1 or Character < 1 then
					return
				end

				SetCursor(Document, CursorLine, Character)
				CommandBarAt = -math.huge
				OnChanged(true)
			end)
		end

		OnChanged(true)
	end

	Cleaner:Add(function()
		Bound:Destroy()
		ActiveScript, ActiveDocument = nil, nil
	end)
	Cleaner:Connect(StudioService:GetPropertyChangedSignal("ActiveScript"), Bind)
	Cleaner:Connect(ScriptEditorService.TextDocumentDidOpen, function()
		if ActiveScript and not ActiveDocument then
			Bind()
		end
	end)
	Cleaner:Connect(ScriptEditorService.TextDocumentDidClose, function(Document : ScriptDocument)
		if Document == ActiveDocument then
			task.defer(Bind)
		end
	end)
	Cleaner:Connect(ScriptEditorService.TextDocumentDidChange, function(Document : ScriptDocument)
		if IsCommandBar(Document) then
			CommandBarAt = os.clock()
			OnChanged(true)

			return
		end

		if Document ~= ActiveDocument then
			return
		end

		-- The text may have changed at the same byte position.
		RawCharacter = nil
		ReadCursor(Document)
		EditedAt = os.clock()
		CommandBarAt = -math.huge
		OnChanged(true)
	end)
	Cleaner:Add(task.spawn(function()
		while true do
			task.wait(0.1)

			local Source = StudioService.ActiveScript
			local Current = if Source and Source:IsA("LuaSourceContainer") then Source else nil
			if Current ~= ActiveScript then
				Bind()

				continue
			end

			local Document = ActiveDocument
			if not Document then
				if ActiveScript and FindDocument(ActiveScript) then
					Bind()
				end

				continue
			end

			local OldLine, OldColumn = Line, Column
			ReadCursor(Document)
			if Line ~= OldLine or Column ~= OldColumn then
				CommandBarAt = -math.huge
				OnChanged(true)
			end
		end
	end))
	Bind()

	return Cleaner
end

return table.freeze({
	GetSnapshot = GetSnapshot,
	UsingCommandBar = UsingCommandBar,
	Expiries = Expiries,
	Start = Start,
})
