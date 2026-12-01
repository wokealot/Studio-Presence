--!strict

--|| Imports ||--
local Config = require(script.Parent.Parent.Config)

--|| Variables ||--
local Prefix = `{Config.Name}.`

--|| Functions ||--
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

return table.freeze({
	Get = Get,
	Set = Set,
	GetPort = GetPort,
})
