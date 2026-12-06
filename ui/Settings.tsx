import { motion } from "framer-motion";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Check, Download, Folder, HardDrive, MemoryStick, Monitor, Save, Terminal } from "lucide-react";
import type { CSSProperties } from "react";
import type { LauncherState } from "./types";

type SettingsValue = Pick<
  LauncherState,
  "theme" | "memory_mb" | "recommended_memory_mb" | "total_ram_mb" | "maximum_memory_mb" | "java_path" | "game_directory" | "settings_directory"
>;

interface Props {
  value: SettingsValue;
  onChange: (value: SettingsValue) => void;
  onSave: () => void;
  onError: (message: string) => void;
  saving: boolean;
  saved: boolean;
}

export default function Settings({ value, onChange, onSave, onError, saving, saved }: Props) {
  const totalGb = value.total_ram_mb / 1024;
  const safePercent = Math.min(100, (value.maximum_memory_mb / value.total_ram_mb) * 100);
  const allocatedPercent = Math.min(100, (value.memory_mb / value.total_ram_mb) * 100);
  const isWindows = navigator.userAgent.includes("Windows");
  const javaOs = isWindows ? "windows" : navigator.userAgent.includes("Mac") ? "mac" : "linux";
  const javaDownloadUrl = `https://adoptium.net/temurin/releases/?version=25&os=${javaOs}&arch=x64&package=jdk`;

  return (
    <div className="mx-auto max-w-3xl">
      <div className="mb-6">
        <h1 className="text-2xl font-semibold tracking-tight text-white">Settings</h1>
        <p className="mt-1.5 text-sm text-slate-400">Make MApple feel right at home on your Mac.</p>
      </div>

      <div className="settings-group">
        <div className="settings-heading"><Monitor size={16} /> Appearance</div>
        <div className="settings-row items-center justify-between">
          <div>
            <div className="text-sm font-medium text-slate-200">App theme</div>
            <div className="mt-1 text-xs text-slate-500">Choose how MApple looks on this device.</div>
          </div>
          <div className="flex rounded-xl border border-white/[0.08] bg-black/20 p-1">
            {(["dark", "light", "system"] as const).map((theme) => (
              <motion.button
                key={theme}
                onClick={() => onChange({ ...value, theme })}
                whileTap={{ scale: 0.97 }}
                className={`rounded-lg px-3 py-1.5 text-xs capitalize transition ${value.theme === theme ? "bg-white/10 text-white shadow-sm" : "text-slate-500 hover:text-slate-200"}`}
              >
                {theme}
              </motion.button>
            ))}
          </div>
        </div>
      </div>

      <div className="settings-group mt-4">
        <div className="settings-heading"><MemoryStick size={16} /> Memory allocation</div>
        <div className="settings-row block">
          <div className="memory-summary">
            <div>
              <div className="text-sm font-medium text-slate-200">Minecraft memory</div>
              <div className="mt-1 text-xs text-slate-500">{totalGb.toFixed(1)} GB detected · reserves 2 GB for your system where possible.</div>
            </div>
            <div className="memory-values">
              <button
                className="secondary-button"
                onClick={() => onChange({ ...value, memory_mb: value.recommended_memory_mb })}
              >
                Recommended · {(value.recommended_memory_mb / 1024).toFixed(1)} GB
              </button>
              <div className="whitespace-nowrap rounded-lg border border-indigo-300/15 bg-indigo-300/[0.07] px-3 py-1.5 text-sm font-semibold tabular-nums text-indigo-200">
                {(value.memory_mb / 1024).toFixed(1)} GB
              </div>
            </div>
          </div>

          <input
            aria-label="Minecraft memory allocation"
            className="memory-slider mt-6 w-full"
            type="range"
            min={512}
            max={value.maximum_memory_mb}
            step={128}
            value={value.memory_mb}
            style={{ "--slider-progress": `${allocatedPercent}%` } as CSSProperties}
            onChange={(event) => onChange({ ...value, memory_mb: Number(event.target.value) })}
          />
          <div className="memory-visualization">
            <div className="mb-2 flex items-center justify-between text-[10px] text-slate-500"><span>0 GB</span><span>{totalGb.toFixed(1)} GB total</span></div>
            <div className="relative h-2 overflow-hidden rounded-full bg-white/[0.07]">
              <div className="absolute inset-y-0 left-0 rounded-full bg-emerald-400/25" style={{ width: `${safePercent}%` }} />
              <div className="absolute inset-y-0 left-0 rounded-full bg-gradient-to-r from-indigo-500 to-sky-400" style={{ width: `${allocatedPercent}%` }} />
              <div className="absolute inset-y-[-2px] w-px bg-emerald-200/80" style={{ left: `${safePercent}%` }} />
            </div>
            <div className="mt-2 flex items-center gap-4 text-[10px] text-slate-500">
              <span className="inline-flex items-center gap-1.5"><span className="h-1.5 w-1.5 rounded-full bg-indigo-400" /> Minecraft</span>
              <span className="inline-flex items-center gap-1.5"><span className="h-1.5 w-1.5 rounded-full bg-emerald-300/70" /> Recommended safe limit</span>
            </div>
          </div>
        </div>
      </div>

      <div className="settings-group mt-4">
        <div className="settings-heading"><Terminal size={16} /> Java runtime</div>
        <div className="settings-row block">
          <label htmlFor="java-path" className="text-sm font-medium text-slate-200">Java executable path</label>
          <p className="mb-3 mt-1 text-xs text-slate-500">Minecraft 26.x needs Java 25 or newer; older releases may need a different version. Leave blank to use Java from PATH, or enter its full executable path.</p>
          <input
            id="java-path"
            value={value.java_path}
            onChange={(event) => onChange({ ...value, java_path: event.target.value })}
            placeholder={isWindows ? "C:\\Program Files\\Eclipse Adoptium\\jdk-25…\\bin\\java.exe" : "/path/to/java"}
            className="field-input w-full"
          />
          <button
            type="button"
            onClick={() => void openUrl(javaDownloadUrl).catch((error) => onError(String(error)))}
            className="secondary-button mt-3"
          >
            <Download size={14} /> Download Java 25
          </button>
        </div>
      </div>

      <div className="settings-group mt-4">
        <div className="settings-heading"><HardDrive size={16} /> Storage</div>
        <StorageRow title="Game files" path={value.game_directory} />
        <StorageRow title="Settings & profiles" path={value.settings_directory} />
      </div>

      <div className="mt-5 flex items-center justify-end gap-3">
        {saved && <span className="inline-flex items-center gap-1.5 text-xs text-emerald-300"><Check size={14} /> Saved</span>}
        <motion.button
          whileHover={{ y: -1 }}
          whileTap={{ scale: 0.98 }}
          onClick={onSave}
          disabled={saving}
          className="inline-flex h-10 items-center gap-2 rounded-xl bg-indigo-500 px-4 text-xs font-semibold text-white shadow-md shadow-indigo-950/30 transition hover:bg-indigo-400 disabled:opacity-60"
        >
          <Save size={14} /> {saving ? "Saving…" : "Save changes"}
        </motion.button>
      </div>
    </div>
  );
}

function StorageRow({ title, path }: { title: string; path: string }) {
  return (
    <div className="settings-row border-t border-white/[0.06]">
      <Folder size={16} className="shrink-0 text-slate-500" />
      <div>
        <div className="text-xs font-medium text-slate-300">{title}</div>
        <div className="mt-1 break-all font-mono text-[10px] text-slate-500">{path || "Unavailable"}</div>
      </div>
    </div>
  );
}
