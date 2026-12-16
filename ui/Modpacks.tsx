import { invoke } from "@tauri-apps/api/core";
import { Boxes, LoaderCircle, Play, Search } from "lucide-react";
import { useEffect, useState } from "react";

interface ModrinthProject {
  id: string;
  title: string;
  description: string;
  author: string;
  downloads: number;
  icon_url: string | null;
}

interface InstalledModpack {
  id: string;
  name: string;
  version: string;
  game_version: string;
  loader: string;
  loader_version: string;
  icon_url: string | null;
}

export default function Modpacks({ gameVersion, onError, onLaunch }: {
  gameVersion: string;
  onError: (reason: unknown) => void;
  onLaunch: (id: string, name: string) => void;
}) {
  const [resolvedVersion, setResolvedVersion] = useState(gameVersion);
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<ModrinthProject[]>([]);
  const [packs, setPacks] = useState<InstalledModpack[]>([]);
  const [searching, setSearching] = useState(false);
  const [installing, setInstalling] = useState("");
  const [loading, setLoading] = useState(true);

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

  const refresh = async () => {
    setLoading(true);
    try {
      setPacks(await invoke<InstalledModpack[]>("get_installed_modpacks"));
    } catch (reason) {
      onError(reason);
    } finally {
      setLoading(false);
    }
  };
  useEffect(() => { void refresh(); }, []);

  const search = async () => {
    setSearching(true);
    try {
      setResults(await invoke<ModrinthProject[]>("search_modrinth_projects", {
        query,
        projectType: "modpack",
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
      await invoke("install_modrinth_modpack", {
        projectId: project.id,
        gameVersion: resolvedVersion,
        iconUrl: project.icon_url,
      });
      await refresh();
    } catch (reason) {
      onError(reason);
    } finally {
      setInstalling("");
    }
  };

  return (
    <div className="mx-auto max-w-3xl">
      <h1 className="text-2xl font-semibold tracking-tight text-white">Modpacks</h1>
      <p className="mt-1 text-xs text-slate-400">Discover Fabric and Forge modpacks. Each pack gets its own game folder.</p>

      <section className="settings-group mt-6">
        <div className="settings-heading"><Boxes size={15} /> Browse Modrinth modpacks <span className="ml-auto text-[11px] text-slate-500">Fabric · Forge · Minecraft {resolvedVersion}</span></div>
        <div className="flex gap-2 p-4">
          <input className="field-input min-w-0 flex-1" value={query} onChange={(event) => setQuery(event.target.value)} onKeyDown={(event) => { if (event.key === "Enter") void search(); }} placeholder="Search Modrinth modpacks" />
          <button onClick={() => void search()} disabled={resolvedVersion === "latest release" || searching || installing !== ""} className="primary-button">{searching ? <LoaderCircle size={15} className="animate-spin" /> : <Search size={15} />} Search</button>
        </div>
        {results.length > 0 && <div className="divide-y divide-white/[0.06] border-t border-white/[0.06]">
          {results.map((project) => (
            <article key={project.id} className="flex items-center gap-3 px-4 py-3">
              {project.icon_url ? <img src={project.icon_url} alt="" className="h-10 w-10 shrink-0 rounded-lg object-cover" /> : <div className="h-10 w-10 shrink-0 rounded-lg bg-violet-400/10" />}
              <div className="min-w-0 flex-1">
                <h2 className="truncate text-sm font-medium text-slate-100">{project.title}</h2>
                <p className="truncate text-[11px] text-slate-400">{project.description}</p>
                <p className="mt-1 text-[10px] text-slate-500">by {project.author} · {project.downloads.toLocaleString()} downloads</p>
              </div>
              <button onClick={() => void install(project)} disabled={installing !== ""} className="primary-button">
                {installing === project.id ? <LoaderCircle size={15} className="animate-spin" /> : null}
                {installing === project.id ? "Installing…" : "Install"}
              </button>
            </article>
          ))}
        </div>}
      </section>

      <section className="settings-group mt-6">
        <div className="settings-heading">Installed modpacks <span className="ml-auto text-[11px] text-slate-500">{packs.length}</span></div>
        {loading ? <div className="p-8 text-center text-xs text-slate-400">Loading installed modpacks…</div> : packs.length === 0 ? (
          <p className="p-8 text-center text-xs text-slate-400">No modpacks installed yet.</p>
        ) : <div className="divide-y divide-white/[0.06]">
          {packs.map((pack) => (
            <article key={pack.id} className="flex items-center gap-3 px-4 py-3">
              {pack.icon_url ? <img src={pack.icon_url} alt="" className="h-10 w-10 shrink-0 rounded-lg object-cover" /> : <div className="h-10 w-10 shrink-0 rounded-lg bg-violet-400/10" />}
              <div className="min-w-0 flex-1">
                <h2 className="truncate text-sm font-medium text-slate-100">{pack.name}</h2>
                <p className="text-[11px] text-slate-400">Minecraft {pack.game_version} · {pack.loader === "forge" ? "Forge" : "Fabric"} {pack.loader_version} · {pack.version}</p>
              </div>
              <button onClick={() => onLaunch(pack.id, pack.name)} className="primary-button"><Play size={15} /> Play</button>
            </article>
          ))}
        </div>}
      </section>
    </div>
  );
}
