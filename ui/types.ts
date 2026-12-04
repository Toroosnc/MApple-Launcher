export type Page =
  | "Home"
  | "Versions"
  | "Mods"
  | "Modpacks"
  | "Servers"
  | "Accounts"
  | "Settings";

export interface LauncherState {
  username: string;
  version: string;
  launch_mode: "Vanilla" | "Fabric";
  memory_mb: number;
  recommended_memory_mb: number;
  total_ram_mb: number;
  maximum_memory_mb: number;
  theme: "dark" | "light" | "system";
  java_path: string;
  client_id: string;
  authenticated: boolean;
  skin_variant: "classic" | "slim";
  game_directory: string;
  settings_directory: string;
}
