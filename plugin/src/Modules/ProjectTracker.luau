--!strict

--|| Services ||--
local MarketplaceService = game:GetService("MarketplaceService")

--|| Imports ||--
local Trove = require(script.Parent.Parent.Packages.Trove)

--|| Types ||--
export type Place = {
	PlaceName: string,
	ProjectName: string?,
	PlaceId: number,
	GameId: number,
}

--|| Variables ||--
local ProjectName : string? = nil
local ResolvedFor = 0

--|| Functions ||--
local function ResolveProjectName(OnChanged : () -> ())
	local PlaceId = game.PlaceId
	if PlaceId == 0 or PlaceId == ResolvedFor then
		return
	end

	ResolvedFor = PlaceId

	task.spawn(function()
		local Ok, Info = pcall(MarketplaceService.GetProductInfo, MarketplaceService, PlaceId)
		if not Ok or type(Info) ~= "table" or type(Info.Name) ~= "string" then
			return
		end

		ProjectName = Info.Name
		OnChanged()
	end)
end

local function GetPlace(): Place
	return {
		PlaceName = game.Name,
		ProjectName = if game.PlaceId ~= 0 then ProjectName else nil,
		PlaceId = game.PlaceId,
		GameId = game.GameId,
	}
end

local function ToWire(Place : Place, SendNames : boolean): { [string]: any }
	return {
		place_name = if SendNames then Place.PlaceName else nil,
		project_name = if SendNames then Place.ProjectName else nil,
		place_id = Place.PlaceId,
		game_id = Place.GameId,
	}
end

local function Start(OnChanged : () -> ()): Trove.Trove
	local Cleaner = Trove.new()

	local function Changed()
		ResolveProjectName(OnChanged)
		OnChanged()
	end

	Cleaner:Connect(game:GetPropertyChangedSignal("Name"), Changed)
	Cleaner:Connect(game:GetPropertyChangedSignal("PlaceId"), Changed)
	ResolveProjectName(OnChanged)

	return Cleaner
end

return table.freeze({
	GetPlace = GetPlace,
	ToWire = ToWire,
	Start = Start,
})
