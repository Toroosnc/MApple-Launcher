import { motion } from "framer-motion";
import { invoke } from "@tauri-apps/api/core";
import { Check, ChevronDown, Layers3, LoaderCircle, Save, Search } from "lucide-react";
import { useEffect, useState } from "react";

interface Props {
  version: string;
  launchMode: "Vanilla" | "Fabric";
  onSave: (version: string, launchMode: "Vanilla" | "Fabric") => Promise<void>;
  onError: (message: string) => void;
}

export default function Versions({ version, launchMode, onSave, onError }: Props) {
  const [versions, setVersions] = useState<string[]>([]);
  const [fabricVersions, setFabricVersions] = useState<string[] | null>(null);
  const [selectedVersion, setSelectedVersion] = useState(version);
  const [selectedMode, setSelectedMode] = useState(launchMode);
  const [fabricNotice, setFabricNotice] = useState("");
  const [versionQuery, setVersionQuery] = useState("");
  const [versionPickerOpen, setVersionPickerOpen] = useState(false);
  const [loading, setLoading] = useState(true);
  const [fabricLoading, setFabricLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const availableVersions = selectedMode === "Fabric"
    ? versions.filter((release) => fabricVersions?.includes(release))
    : versions;
  const filteredVersions = availableVersions.filter((release) => release.includes(versionQuery.trim()));

  useEffect(() => {
    let active = true;
    const releasesRequest = invoke<string[]>("get_release_versions");
    const fabricRequest = invoke<string[]>("get_fabric_versions");
    void releasesRequest.then(
      (releases) => {
        if (!active) return;
        setVersions(releases);
        setLoading(false);
        if (launchMode === "Vanilla" && !releases.includes(version) && releases[0]) {
          setSelectedVersion(releases[0]);
        }
      },
      (error) => {
        if (!active) return;
        setLoading(false);
        onError(error instanceof Error ? error.message : String(error));
      },
    );
    void fabricRequest.then(
      (supported) => {
        if (!active) return;
        setFabricVersions(supported);
        setFabricLoading(false);
      },
      (error) => {
        if (!active) return;
        setFabricLoading(false);
        setFabricNotice(`Could not load Fabric-compatible releases: ${error instanceof Error ? error.message : String(error)}`);
      },
    );
    void Promise.allSettled([releasesRequest, fabricRequest]).then(([releasesResult, fabricResult]) => {
      if (!active) return;
      const releases = releasesResult.status === "fulfilled" ? releasesResult.value : [];
      if (fabricResult.status === "fulfilled") {
        const supported = fabricResult.value;
        if (launchMode === "Fabric" && !supported.includes(version)) {
          const next = releases.find((release) => supported.includes(release));
          if (next) {
            setSelectedVersion(next);
            setFabricNotice(`${version} is not supported by Fabric. Switched to the newest compatible release, ${next}.`);
          } else {
            setFabricNotice("Fabric-compatible releases could not be found.");
          }
        }
      }
    });
    return () => { active = false; };
  }, [onError, version, launchMode]);

  const save = async () => {
    setSaving(true);
    try {
      await onSave(selectedVersion, selectedMode);
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="mx-auto max-w-3xl">
      <div className="mb-6">
        <h1 className="text-2xl font-semibold tracking-tight text-white">Versions</h1>
        <p className="mt-1.5 text-sm text-slate-400">Choose the Minecraft release and loader for your next launch.</p>
      </div>
      <section className="settings-group version-card">
        <div className="settings-heading"><Layers3 size={16} /> Launch profile</div>
        <div className="version-form">
          <label className="text-xs font-medium text-slate-300">Minecraft release</label>
          <div className="version-picker">
            <motion.button
              type="button"
              aria-expanded={versionPickerOpen}
              aria-haspopup="listbox"
              disabled={loading || availableVersions.length === 0}
              whileTap={{ scale: 0.995 }}
              onClick={() => setVersionPickerOpen((open) => !open)}
              className="version-picker-trigger"
            >
              <span className="version-picker-icon"><Layers3 size={16} /></span>
              <span className="min-w-0 flex-1 text-left">
                <span className="block text-sm font-semibold">{selectedVersion || "Select a release"}</span>
                <span className="mt-1 block text-[10px] text-slate-500">Official Minecraft release</span>
              </span>
              <ChevronDown size={16} className={`version-picker-chevron ${versionPickerOpen ? "version-picker-chevron-open" : ""}`} />
            </motion.button>
            {versionPickerOpen && (
              <div className="version-picker-menu">
                <label className="version-search">
                  <Search size={14} />
                  <input
                    autoFocus
                    value={versionQuery}
                    onChange={(event) => setVersionQuery(event.target.value)}
                    onKeyDown={(event) => event.key === "Escape" && setVersionPickerOpen(false)}
                    placeholder="Search versions…"
                    aria-label="Search Minecraft releases"
                  />
                </label>
                <div className="version-options" role="listbox" aria-label="Minecraft releases">
                  {filteredVersions.map((release) => (
                    <button
                      type="button"
                      role="option"
                      aria-selected={release === selectedVersion}
                      key={release}
                      onClick={() => {
                        setSelectedVersion(release);
                        setVersionPickerOpen(false);
                        setVersionQuery("");
                      }}
                      className={`version-option ${release === selectedVersion ? "version-option-selected" : ""}`}
                    >
                      <span>{release}</span>
                      {release === selectedVersion && <Check size={14} />}
                    </button>
                  ))}
                  {filteredVersions.length === 0 && <p className="px-3 py-5 text-center text-xs text-slate-500">No matching releases.</p>}
                </div>
                <div className="version-picker-footer">{availableVersions.length} {selectedMode === "Fabric" ? "Fabric-compatible" : "official"} releases</div>
              </div>
            )}
          </div>
          <p className="text-[11px] leading-5 text-slate-500">
            {loading || (selectedMode === "Fabric" && fabricLoading)
              ? <span className="inline-flex items-center gap-2"><LoaderCircle size={12} className="animate-spin" /> Loading {selectedMode === "Fabric" ? "Fabric-compatible releases…" : "official releases…"}</span>
              : `${availableVersions.length} ${selectedMode === "Fabric" ? "Fabric-compatible" : "official"} releases available.`}
          </p>
          {fabricNotice && <p className="fabric-notice">{fabricNotice}</p>}

          <fieldset className="version-loader">
            <legend className="text-xs font-medium text-slate-300">Launch type</legend>
            <div className="grid gap-3 sm:grid-cols-2">
              {(["Vanilla", "Fabric"] as const).map((mode) => (
                <motion.button
                  type="button"
                  key={mode}
                  whileTap={{ scale: 0.98 }}
                  disabled={mode === "Fabric" && (fabricLoading || fabricVersions === null)}
                  onClick={() => {
                    setSelectedMode(mode);
                    if (mode === "Fabric" && !fabricVersions?.includes(selectedVersion)) {
                      const next = versions.find((release) => fabricVersions?.includes(release));
                      if (next) {
                        setSelectedVersion(next);
                        setFabricNotice(`${selectedVersion} is not supported by Fabric. Switched to the newest compatible release, ${next}.`);
                      } else {
                        setFabricNotice("Fabric-compatible releases could not be found.");
                      }
                    } else {
                      setFabricNotice("");
                    }
                  }}
                  className={`version-mode ${selectedMode === mode ? "version-mode-selected" : ""}`}
                >
                  <span className="text-sm font-medium">{mode}</span>
                  <span className="mt-1 block text-[11px] text-slate-500">{mode === "Vanilla" ? "Official unmodded game" : "Fabric Loader and compatible mods"}</span>
                </motion.button>
              ))}
            </div>
          </fieldset>

          <div className="version-current">
            Current: <strong>{version}</strong> · <strong>{launchMode}</strong>
          </div>
          <div className="flex justify-end">
            <motion.button whileTap={{ scale: 0.98 }} disabled={loading || saving || !selectedVersion || !availableVersions.includes(selectedVersion)} onClick={() => void save()} className="primary-button">
              <Save size={15} /> <span>{saving ? "Saving…" : "Save launch profile"}</span>
            </motion.button>
          </div>
        </div>
      </section>
    </div>
  );
}
