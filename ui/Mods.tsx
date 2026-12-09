import { invoke } from "@tauri-apps/api/core";
import { openPath } from "@tauri-apps/plugin-opener";
import { FolderOpen, LoaderCircle, Power, RefreshCw, Trash2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";

interface InstalledMod {
  filename: string;
  name: string;
  id: string | null;
  version: string | null;
  description: string | null;
  icon: number[] | null;
  enabled: boolean;
  compatibility: "compatible" | "potentially_incompatible" | "unknown";
}

interface ModrinthProject {
  id: string;
  title: string;
  description: string;
  author: string;
  downloads: number;
  icon_url: string | null;
}

function iconDataUrl(bytes: number[]) {
  const signature = bytes.slice(0, 12).map((byte) => byte.toString(16).padStart(2, "0")).join("");
  const type = signature.startsWith("89504e470d0a1a0a") ? "image/png"
    : signature.startsWith("ffd8ff") ? "image/jpeg"
    : signature.startsWith("47494638") ? "image/gif"
    : signature.startsWith("52494646") && signature.slice(16, 24) === "57454250" ? "image/webp"
    : "image/png";
  return `data:${type};base64,${btoa(String.fromCharCode(...bytes))}`;
}

export default function Mods({ gameVersion, launchMode, onError, onStatus }: {
  gameVersion: string;
  launchMode: "Vanilla" | "Fabric";
  onError: (reason: unknown) => void;
  onStatus: (status: string) => void;
}) {
  const [mods, setMods] = useState<InstalledMod[]>([]);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState("");
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<ModrinthProject[]>([]);
  const [searching, setSearching] = useState(false);
  const [installing, setInstalling] = useState("");
  const [resolvedVersion, setResolvedVersion] = useState(gameVersion);

  useEffect(() => {
    let active = true;
    if (gameVersion === "latest release") {
      void invoke<string[]>("get_release_versions").then((versions) => {
        if (active && versions[0]) setResolvedVersion(versions[0]);
      }).catch(onError);
    } else {
      setResolvedVersion(gameVersion);
    }
    return () => { active = false; };
  }, [gameVersion, onError]);

  const refresh = useCallback(async () => {
    setLoading(true);
    try {
      setMods(await invoke<InstalledMod[]>("get_installed_mods", { gameVersion: resolvedVersion, launchMode }));
    } catch (reason) {
      onError(reason);
    } finally {
      setLoading(false);
    }
  }, [resolvedVersion, launchMode, onError]);

  useEffect(() => { void refresh(); }, [refresh]);

  const search = async () => {
    setSearching(true);
    try {
      setResults(await invoke<ModrinthProject[]>("search_modrinth_projects", {
        query,
        projectType: "mod",
        gameVersion: resolvedVersion,
      }));
    } catch (reason) {
      onError(reason);
    } finally {
      setSearching(false);
    }
  };

  const install = async (project: ModrinthProject) => {
    setInstalling(project.id);
    try {
      const message = await invoke<string>("install_modrinth_mod", { projectId: project.id, gameVersion: resolvedVersion });
      onStatus(message);
      await refresh();
    } catch (reason) {
      onError(reason);
    } finally {
      setInstalling("");
    }
  };

  const update = async (mod: InstalledMod, enabled: boolean) => {
    setBusy(mod.filename);
    try {
      await invoke("set_installed_mod_enabled", { filename: mod.filename, enabled });
      await refresh();
    } catch (reason) {
      onError(reason);
    } finally {
      setBusy("");
    }
  };

  const remove = async (mod: InstalledMod) => {
    setBusy(mod.filename);
    try {
      await invoke("delete_installed_mod", { filename: mod.filename });
      await refresh();
    } catch (reason) {
      onError(reason);
    } finally {
      setBusy("");
    }
  };

  const openModsFolder = async () => {
    try {
      await openPath(await invoke<string>("get_mods_directory"));
    } catch (reason) {
      onError(reason);
    }
  };
  const incompatibleCount = mods.filter((mod) => mod.compatibility === "potentially_incompatible").length;

  return (
    <div className="mx-auto max-w-3xl">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight text-white">Mods</h1>
          <p className="mt-1 text-xs text-slate-400">Manage mods in your local Minecraft mods folder.</p>
          <p className="mt-1 text-[11px] text-slate-500">Checking for Minecraft {gameVersion} · {launchMode}</p>
        </div>
        <div className="flex gap-2">
          <button onClick={() => void refresh()} disabled={loading} className="primary-button">
            {loading ? <LoaderCircle size={15} className="animate-spin" /> : <RefreshCw size={15} />} Refresh
          </button>
          <button onClick={() => void openModsFolder()} className="primary-button">
            <FolderOpen size={15} /> Open folder
          </button>
        </div>
      </div>

      <section className="settings-group mt-6">
        <div className="settings-heading">Browse Modrinth mods <span className="ml-auto text-[11px] text-slate-500">Fabric · Minecraft {resolvedVersion}</span></div>
        <div className="flex gap-2 p-4">
          <input className="field-input min-w-0 flex-1" value={query} onChange={(event) => setQuery(event.target.value)} onKeyDown={(event) => { if (event.key === "Enter") void search(); }} placeholder="Search mods on Modrinth" />
          <button onClick={() => void search()} disabled={resolvedVersion === "latest release" || searching || installing !== ""} className="primary-button">{searching ? <LoaderCircle size={15} className="animate-spin" /> : null}Search</button>
        </div>
        {launchMode !== "Fabric" && <p className="px-4 pb-4 text-xs text-amber-200">Choose Fabric in Versions to install mods into this profile.</p>}
        {results.length > 0 && <div className="divide-y divide-white/[0.06] border-t border-white/[0.06]">
          {results.map((project) => (
            <article key={project.id} className="flex items-center gap-3 px-4 py-3">
              {project.icon_url ? <img src={project.icon_url} alt="" className="h-10 w-10 shrink-0 rounded-lg object-cover" /> : <div className="h-10 w-10 shrink-0 rounded-lg bg-indigo-400/10" />}
              <div className="min-w-0 flex-1">
                <h2 className="truncate text-sm font-medium text-slate-100">{project.title}</h2>
                <p className="truncate text-[11px] text-slate-400">{project.description}</p>
                <p className="mt-1 text-[10px] text-slate-500">by {project.author} · {project.downloads.toLocaleString()} downloads</p>
              </div>
              <button onClick={() => void install(project)} disabled={launchMode !== "Fabric" || installing !== ""} className="primary-button">
                {installing === project.id ? <LoaderCircle size={15} className="animate-spin" /> : null}
                {installing === project.id ? "Installing…" : "Install"}
              </button>
            </article>
          ))}
        </div>}
      </section>

      <section className="settings-group mt-6">
        <div className="settings-heading">Installed mods <span className="ml-auto text-[11px] text-slate-500">{mods.length}</span></div>
        {incompatibleCount > 0 && (
          <p role="status" className="border-b border-amber-300/10 bg-amber-300/[0.06] px-4 py-3 text-xs text-amber-200">
            {incompatibleCount} mod{incompatibleCount === 1 ? "" : "s"} may not match this Minecraft profile. You can still launch the game.
          </p>
        )}
        {loading && mods.length === 0 ? (
          <div className="flex items-center justify-center gap-2 p-10 text-xs text-slate-400"><LoaderCircle size={15} className="animate-spin" /> Scanning mods folder…</div>
        ) : mods.length === 0 ? (
          <p className="p-8 text-center text-xs text-slate-400">No mods found. Add .jar files to the mods folder to see them here.</p>
        ) : (
          <div className="divide-y divide-white/[0.06]">
            {mods.map((mod) => (
              <article key={mod.filename} className="flex items-center gap-3 px-4 py-3">
                {mod.icon ? (
                  <img className="h-10 w-10 shrink-0 rounded-lg object-cover" src={iconDataUrl(mod.icon)} alt="" />
                ) : (
                  <div className="grid h-10 w-10 shrink-0 place-items-center rounded-lg bg-indigo-400/10 text-xs font-semibold text-indigo-200">{mod.name.slice(0, 2).toUpperCase()}</div>
                )}
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                    <h2 className="truncate text-sm font-medium text-slate-100">{mod.name}</h2>
                    {mod.version && <span className="text-[11px] text-slate-400">{mod.version}</span>}
                    <span className={`rounded-full px-2 py-0.5 text-[10px] ${mod.enabled ? "bg-emerald-400/10 text-emerald-300" : "bg-slate-400/10 text-slate-400"}`}>{mod.enabled ? "Enabled" : "Disabled"}</span>
                    <span className={`rounded-full px-2 py-0.5 text-[10px] ${mod.compatibility === "compatible" ? "bg-emerald-400/10 text-emerald-300" : mod.compatibility === "potentially_incompatible" ? "bg-amber-400/10 text-amber-200" : "bg-slate-400/10 text-slate-400"}`}>
                      {mod.compatibility === "compatible" ? "Compatible" : mod.compatibility === "potentially_incompatible" ? "Potentially incompatible" : "Unknown"}
                    </span>
                  </div>
                  <p className="truncate text-[11px] text-slate-500">{mod.description || mod.id || mod.filename}</p>
                </div>
                <button aria-label={mod.enabled ? `Disable ${mod.name}` : `Enable ${mod.name}`} title={mod.enabled ? "Disable mod" : "Enable mod"} disabled={busy !== ""} onClick={() => void update(mod, !mod.enabled)} className="rounded-lg p-2 text-slate-400 transition hover:bg-white/[0.06] hover:text-slate-100 disabled:opacity-50">
                  {busy === mod.filename ? <LoaderCircle size={15} className="animate-spin" /> : <Power size={15} />}
                </button>
                <button aria-label={`Delete ${mod.name}`} title="Delete mod" disabled={busy !== ""} onClick={() => void remove(mod)} className="rounded-lg p-2 text-slate-400 transition hover:bg-rose-400/10 hover:text-rose-300 disabled:opacity-50">
                  <Trash2 size={15} />
                </button>
              </article>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
