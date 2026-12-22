export const SETTINGS_SECTIONS = [
  { id: "settings-update", title: "Application" },
  { id: "settings-profiles", title: "Profiles" },
  { id: "settings-appearance", title: "Appearance" },
  { id: "settings-bookmarks", title: "Bookmarks" },
  { id: "settings-downloads", title: "Downloads" },
  { id: "settings-file-handlers", title: "File Handlers" },
  { id: "settings-privacy", title: "Privacy" },
  { id: "settings-adblock", title: "Ad blocker" },
  { id: "settings-search", title: "Search" },

  { id: "settings-startup", title: "Startup" },
  { id: "settings-sync", title: "Sync" },
  { id: "settings-system", title: "System" },
  { id: "settings-tabs", title: "Tabs" },
  { id: "settings-ai", title: "AI/Agent" },
  { id: "settings-deskdrive", title: "DeskDrive" },
  { id: "settings-automation", title: "Automation" },
  { id: "settings-mcp", title: "MCP server" },
] as const;

export type SettingsSectionId = (typeof SETTINGS_SECTIONS)[number]["id"];
