--!strict

local Config = require(script.Parent.Parent.Config)
local SessionManager = require(script.Parent.Parent.Modules.SessionManager)
local Trove = require(script.Parent.Parent.Packages.Trove)

export type Actions = {
	Pair: (Code : string, Port : number?) -> (),
	SetEnabled: (Enabled : boolean) -> (),
	SetSharing: (Sharing : boolean) -> (),
	SetPrivacy: (PrivacyMode : boolean) -> (),
	Reconnect: () -> (),
}

local Good = Color3.fromRGB(34, 197, 94)
local Warn = Color3.fromRGB(245, 158, 11)
local Bad = Color3.fromRGB(239, 68, 68)

local CompanionText = table.freeze({
	Connected = "Connected",
	Connecting = "Connecting…",
	Offline = "Offline",
	Unpaired = "Not paired",
	Incompatible = "Update needed",
	Disabled = "Off",
})

local function ThemeColor(Name : string): Color3
	local Theme = (settings() :: any).Studio.Theme

	return Theme:GetColor((Enum.StudioStyleGuideColor :: any)[Name])
end

local function ApplyTheme(Root : Instance)
	local Items = Root:GetDescendants()
	table.insert(Items, Root)

	for _, Item in Items do
		local Background = Item:GetAttribute("Background")
		local Text = Item:GetAttribute("Text")
		local Stroke = Item:GetAttribute("Stroke")
		local Placeholder = Item:GetAttribute("Placeholder")
		local Scrollbar = Item:GetAttribute("Scrollbar")

		if type(Background) == "string" then
			(Item :: any).BackgroundColor3 = ThemeColor(Background)
		end

		if type(Text) == "string" then
			(Item :: any).TextColor3 = ThemeColor(Text)
		end

		if type(Stroke) == "string" then
			(Item :: any).Color = ThemeColor(Stroke)
		end

		if type(Placeholder) == "string" then
			(Item :: any).PlaceholderColor3 = ThemeColor(Placeholder)
		end

		if type(Scrollbar) == "string" then
			(Item :: any).ScrollBarImageColor3 = ThemeColor(Scrollbar)
		end
	end
end

local function Tint(Value : TextLabel, Color : Color3?)
	Value.TextColor3 = Color or ThemeColor("MainText")
end

local function Create(Plugin : Plugin, Actions : Actions): (Trove.Trove, (Status : SessionManager.Status) -> ())
	local Cleaner = Trove.new()

	local Toolbar = Cleaner:Add(Plugin:CreateToolbar(Config.DisplayName))
	local Button = Toolbar:CreateButton(`{Config.Name}Toggle`, "Show Discord Rich Presence status and pairing", Config.ToolbarIcon, Config.DisplayName)
	Button.ClickableWhenViewportHidden = true

	local Info = DockWidgetPluginGuiInfo.new(Enum.InitialDockState.Right, false, false, 300, 460, 260, 320)
	local Widget = Cleaner:Add(Plugin:CreateDockWidgetPluginGuiAsync(`{Config.Name}Panel`, Info))
	Widget.Title = Config.DisplayName
	Widget.Name = Config.Name

	local Root = script.Parent.Layout:Clone() :: ScrollingFrame
	Root.Name = "Root"
	Root.Parent = Widget

	local Status = Root.Status :: Frame
	local Toggles = Root.Toggles :: Frame
	local Pairing = Root.Pairing :: Frame
	local CodeBox = (Pairing :: any).CodeRow.Code :: TextBox
	local PortBox = (Pairing :: any).PortRow.Port :: TextBox
	local Last : SessionManager.Status? = nil

	;(Root :: any).Header.Version.Text = `v{Config.Version}`
	;(Root :: any).Help.Link.Text = Config.DownloadUrl

	local function Update(Current : SessionManager.Status)
		Last = Current

		local Companion = (Status :: any).Companion.Value :: TextLabel
		Companion.Text = CompanionText[Current.Companion] or Current.Companion
		Tint(Companion, if Current.Companion == "Connected" then Good elseif Current.Companion == "Offline" or Current.Companion == "Incompatible" then Bad else Warn)

		local Discord = (Status :: any).Discord.Value :: TextLabel
		Discord.Text = Current.Discord or "—"
		Tint(Discord, if Current.Discord == "Connected" then Good elseif Current.Discord then Warn else nil)

		;(Status :: any).Activity.Value.Text = Current.Activity
		;(Status :: any).Message.Text = Current.Message
		;(Status :: any).Message.Visible = Current.Message ~= ""

		local Connected = Current.Companion == "Connected"
		;(Toggles :: any).Sharing.Text = if Current.Sharing == nil then "Share on Discord" else `Share on Discord: {if Current.Sharing then "On" else "Off"}`
		;(Toggles :: any).Sharing.Visible = Connected
		;(Toggles :: any).Privacy.Text = if Current.PrivacyMode == nil then "Privacy mode" else `Privacy mode: {if Current.PrivacyMode then "On" else "Off"}`
		;(Toggles :: any).Privacy.Visible = Connected
		;(Toggles :: any).Integration.Text = "Connect to the desktop app"
		;(Toggles :: any).Integration.Visible = not Current.Enabled
		;(Root :: any).Reconnect.Visible = Current.Companion == "Offline" or Current.Companion == "Incompatible"
		;(Root :: any).Help.Visible = not Connected

		Pairing.Visible = not Current.Paired or Current.Companion == "Unpaired"
		if not PortBox:IsFocused() then
			PortBox.Text = tostring(Current.Port)
		end

		Button:SetActive(Widget.Enabled)
	end

	local function SubmitCode()
		local Code = string.gsub(CodeBox.Text, "%D", "")
		if #Code ~= 6 then
			(Status :: any).Message.Text = "Enter the six digits shown in the desktop app."
			;(Status :: any).Message.Visible = true

			return
		end

		CodeBox.Text = ""
		Actions.Pair(Code, tonumber(PortBox.Text))
	end

	Cleaner:Connect(Button.Click, function()
		Widget.Enabled = not Widget.Enabled
	end)
	Cleaner:Connect(Widget:GetPropertyChangedSignal("Enabled"), function()
		Button:SetActive(Widget.Enabled)
	end)
	Cleaner:Connect((Toggles :: any).Sharing.Activated, function()
		if Last then
			Actions.SetSharing(not Last.Sharing)
		end
	end)
	Cleaner:Connect((Toggles :: any).Privacy.Activated, function()
		if Last then
			Actions.SetPrivacy(not Last.PrivacyMode)
		end
	end)
	Cleaner:Connect((Toggles :: any).Integration.Activated, function()
		if Last then
			Actions.SetEnabled(not Last.Enabled)
		end
	end)
	Cleaner:Connect((Pairing :: any).CodeRow.Pair.Activated, SubmitCode)
	Cleaner:Connect(CodeBox.FocusLost, function(EnterPressed : boolean)
		if EnterPressed then
			SubmitCode()
		end
	end)
	Cleaner:Connect((Root :: any).Reconnect.Activated, Actions.Reconnect)
	Cleaner:Connect((settings() :: any).Studio.ThemeChanged, function()
		ApplyTheme(Root)
		if Last then
			Update(Last)
		end
	end)

	ApplyTheme(Root)
	Button:SetActive(Widget.Enabled)

	return Cleaner, Update
end

return table.freeze({ Create = Create })
