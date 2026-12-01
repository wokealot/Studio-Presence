--!strict

--|| Types ||--
export type Policy = {
	SendProject: boolean,
	SendScriptNames: boolean,
	SendScriptPaths: boolean,
	SendCursor: boolean,
}

--|| Variables ||--
local Closed : Policy = table.freeze({
	SendProject = false,
	SendScriptNames = false,
	SendScriptPaths = false,
	SendCursor = false,
})

--|| Functions ||--
local function FromWire(Wire : any): Policy
	if type(Wire) ~= "table" then
		return Closed
	end

	return {
		SendProject = Wire.send_project == true,
		SendScriptNames = Wire.send_script_names == true,
		SendScriptPaths = Wire.send_script_paths == true,
		SendCursor = Wire.send_cursor == true,
	}
end

local function Restrict(Policy : Policy, LocalPrivacy : boolean): Policy
	if LocalPrivacy then
		return Closed
	end

	return Policy
end

return table.freeze({
	Closed = Closed,
	FromWire = FromWire,
	Restrict = Restrict,
})
