--!strict

--|| Services ||--
local HttpService = game:GetService("HttpService")

--|| Imports ||--
local Config = require(script.Parent.Parent.Config)

--|| Types ||--
export type Result = {
	Reached: boolean,
	Status: number,
	Body: { [string]: any },
	Message: string,
}

--|| Functions ||--
local function Decode(Text : string): { [string]: any }
	local Ok, Value = pcall(HttpService.JSONDecode, HttpService, Text)
	if not Ok or type(Value) ~= "table" then
		return {}
	end

	return Value
end

local function Request(Port : number, Method : string, Path : string, Token : string?, Payload : { [string]: any }?): Result
	local Headers = { ["Content-Type"] = "application/json" }
	if Token then
		Headers["Authorization"] = `Bearer {Token}`
	end

	local Ok, Response = pcall(HttpService.RequestAsync, HttpService, {
		Url = `http://{Config.Host}:{Port}{Path}`,
		Method = Method,
		Headers = Headers,
		Body = if Payload then HttpService:JSONEncode(Payload) else nil,
	})
	if not Ok then
		return { Reached = false, Status = 0, Body = {}, Message = tostring(Response) }
	end

	local Body = Decode(Response.Body)

	return {
		Reached = true,
		Status = Response.StatusCode,
		Body = Body,
		Message = if type(Body.message) == "string" then Body.message else "",
	}
end

return table.freeze({ Request = Request })
