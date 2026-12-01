--!strict

return table.freeze({
	Name = "StudioPresence",
	DisplayName = "Studio Presence",
	Version = "0.1.1",
	Protocol = 1,
	Host = "127.0.0.1",
	DefaultPort = 47821,
	HeartbeatSeconds = 15,
	CursorDebounce = 0.75,
	EditingHold = 120,
	BuildHold = 180,
	CommandBarHold = 30,
	RetryMin = 5,
	RetryMax = 30,
	ToolbarIcon = "",
	DownloadUrl = "https://github.com/wokealot/Studio-Presence/releases/latest",
})
