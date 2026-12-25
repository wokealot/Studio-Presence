--!strict

return table.freeze({
	Name = "StudioPresence",
	DisplayName = "Studio Presence",
	Version = "0.2.7",
	Protocol = 1,
	InstalledToken = "STUDIO_PRESENCE_INSTALL_TOKEN",
	InstalledPort = "STUDIO_PRESENCE_INSTALL_PORT",
	Host = "localhost",
	DefaultPort = 47821,
	HeartbeatSeconds = 15,
	CursorDebounce = 0.05,
	CursorSendInterval = 0.25,
	EditingHold = 120,
	BuildHold = 180,
	CommandBarHold = 30,
	RetryMin = 0.5,
	RetryMax = 5,
	ToolbarIcon = "",
	DownloadUrl = "https://github.com/wokealot/Studio-Presence/releases/latest",
})
