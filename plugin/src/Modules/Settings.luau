--!strict

local Config = require(script.Parent.Parent.Config)

local Prefix = `{Config.Name}.`

local function Get(Plugin : Plugin, Key : string, Default : any): any
	local Ok, Value = pcall(Plugin.GetSetting, Plugin, Prefix .. Key)
	if not Ok or Value == nil then
		return Default
	end

	return Value
end

local function Set(Plugin : Plugin, Key : string, Value : any)
	pcall(Plugin.SetSetting, Plugin, Prefix .. Key, Value)
end

local function GetPort(Plugin : Plugin): number
	local Port = tonumber(Get(Plugin, "Port", Config.DefaultPort))
	if not Port or Port < 1024 or Port > 65535 then
		return Config.DefaultPort
	end

	return math.floor(Port)
end

local function GetConnection(Plugin : Plugin): (string?, number)
	local Stored = Get(Plugin, "Token", nil)
	local Installed = if #Config.InstalledToken == 64 then Config.InstalledToken else nil
	local Token = if type(Stored) == "string" then Stored else Installed
	local Port = if Installed and Token == Installed then tonumber(Config.InstalledPort) or Config.DefaultPort else GetPort(Plugin)

	return Token, Port
end

return table.freeze({
	Get = Get,
	Set = Set,
	GetConnection = GetConnection,
})
