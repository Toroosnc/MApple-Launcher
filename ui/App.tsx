import { AnimatePresence, motion } from "framer-motion";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { AlertCircle, Boxes, Compass, Layers3, LoaderCircle, X } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import Accounts from "./Accounts";
import Home from "./Home";
import Mods from "./Mods";
import Modpacks from "./Modpacks";
import Settings from "./Settings";
import Sidebar from "./Sidebar";
import Versions from "./Versions";
import type { LauncherState, Page } from "./types";

const pageIcons = { Versions: Layers3, Modpacks: Boxes, Servers: Compass };

export default function App() {
  const [page, setPage] = useState<Page>("Home");
  const [launcher, setLauncher] = useState<LauncherState | null>(null);
  const [status, setStatus] = useState("Ready to play.");
  const [error, setError] = useState("");
  const [starting, setStarting] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const [authCode, setAuthCode] = useState("");
  const [skinRefreshKey, setSkinRefreshKey] = useState(0);
  const [uploadingSkin, setUploadingSkin] = useState(false);
  useEffect(() => {
    let active = true;
    const unlisten: Array<() => void> = [];
    void (async () => {
      try {
        unlisten.push(
          await listen<string>("launcher-progress", ({ payload }) => setStatus(payload)),
          await listen<string>("launcher-error", ({ payload }) => {
            setStarting(false);
            setError(payload);
            setStatus("Minecraft could not start.");
          }),
          await listen("launcher-started", () => {
            setStarting(false);
            setStatus("Minecraft is running.");
          }),
          await listen<{ userCode: string; verificationUri: string }>("microsoft-device-code", ({ payload }) => {
            setAuthCode(payload.userCode);
            setStatus(`Enter the code at ${payload.verificationUri}`);
            void openUrl(payload.verificationUri).catch(reportError);
          }),
          await listen<string>("microsoft-login-complete", async ({ payload }) => {
            setAuthCode("");
            setStatus(`Signed in as ${payload}.`);
            setLauncher(await invoke<LauncherState>("get_launcher_state"));
          }),
          await listen<string>("microsoft-login-error", ({ payload }) => setError(payload)),
          await listen<string>("skin-upload-complete", ({ payload }) => {
            setUploadingSkin(false);
            setStatus(payload);
            setSkinRefreshKey((key) => key + 1);
          }),
          await listen<string>("skin-upload-error", ({ payload }) => {
            setUploadingSkin(false);
            setError(payload);
          }),
        );
        const state = await invoke<LauncherState>("get_launcher_state");
        if (active) {
          setLauncher(state);
          document.documentElement.dataset.theme = state.theme;
        }
      } catch (reason) {
        if (active) setError(reason instanceof Error ? reason.message : String(reason));
      }
    })();
    return () => {
      active = false;
      unlisten.forEach((dispose) => dispose());
    };
  }, []);

  const reportError = useCallback((reason: unknown) => setError(reason instanceof Error ? reason.message : String(reason)), []);
  const loadSkin = useCallback(async () => {
    try {
      return await invoke<{ bytes: number[] | null; local: boolean }>("get_skin_preview");
    } catch (reason) {
      reportError(reason);
      throw reason;
    }
  }, []);
  const runAccountAction = async (action: () => Promise<void>) => {
    try {
      setError("");
      await action();
    } catch (reason) {
      reportError(reason);
    }
  };

  const play = async () => {
    setError("");
    setStarting(true);
    setStatus("Preparing Minecraft…");
    try {
      await invoke("launch_game");
    } catch (reason) {
      setStarting(false);
      reportError(reason);
    }
  };

  const playModpack = async (id: string, name: string) => {
    setError("");
    setStarting(true);
    setStatus(`Preparing ${name}…`);
    try {
      await invoke("launch_modpack", { projectId: id });
    } catch (reason) {
      setStarting(false);
      reportError(reason);
    }
  };

  const saveSettings = async () => {
    if (!launcher) return;
    setSaving(true);
    setSaved(false);
    try {
      await invoke("update_launcher_settings", {
        memoryMb: launcher.memory_mb,
        javaPath: launcher.java_path,
        theme: launcher.theme,
      });
      document.documentElement.dataset.theme = launcher.theme;
      setSaved(true);
    } catch (reason) {
      reportError(reason);
    } finally {
      setSaving(false);
    }
  };

  const updateSettings = (value: Pick<LauncherState, "theme" | "memory_mb" | "recommended_memory_mb" | "total_ram_mb" | "maximum_memory_mb" | "java_path" | "game_directory" | "settings_directory">) => {
    setSaved(false);
    if (value.theme !== launcher?.theme) document.documentElement.dataset.theme = value.theme;
    setLauncher((current) => current && { ...current, ...value });
  };

  if (!launcher) {
    return (
      <main className="grid h-screen place-items-center bg-[#111318] text-slate-400">
        <div className="flex items-center gap-3 text-sm"><LoaderCircle className="animate-spin text-indigo-300" size={18} /> Loading MApple Launcher…</div>
        {error && <div className="absolute bottom-8 max-w-xl rounded-xl border border-rose-400/20 bg-rose-400/10 px-4 py-3 text-xs text-rose-200">{error}</div>}
      </main>
    );
  }

  const navigate = (next: Page) => {
    setPage(next);
    setError("");
  };

  const renderPage = () => {
    if (page === "Home") return (
      <Home username={launcher.username} version={launcher.version} launchMode={launcher.launch_mode} memoryMb={launcher.memory_mb} status={status} starting={starting} onPlay={play} onNavigate={navigate} />
    );
    if (page === "Settings") return (
      <Settings value={launcher} onChange={updateSettings} onSave={saveSettings} onError={reportError} saving={saving} saved={saved} />
    );
    if (page === "Versions") return (
      <Versions
        version={launcher.version}
        launchMode={launcher.launch_mode}
        onError={setError}
        onSave={async (version, launchMode) => {
          await invoke("set_game_version", { version, launchMode });
          setLauncher((current) => current && { ...current, version, launch_mode: launchMode });
          setStatus(`Launch profile saved: Minecraft ${version} · ${launchMode}.`);
        }}
      />
    );
    if (page === "Mods") return <Mods gameVersion={launcher.version} launchMode={launcher.launch_mode} onError={reportError} onStatus={setStatus} />;
    if (page === "Modpacks") return <Modpacks gameVersion={launcher.version} onError={reportError} onLaunch={playModpack} />;
    if (page === "Accounts") return (
      <Accounts
        state={launcher}
        status={status}
        authCode={authCode}
        onLoadSkin={loadSkin}
        skinRefreshKey={skinRefreshKey}
        uploadingSkin={uploadingSkin}
        onChooseSkin={async (bytes) => {
          await invoke("import_skin", { bytes });
          setSkinRefreshKey((key) => key + 1);
          setStatus("Skin saved to this profile.");
        }}
        onRemoveSkin={() => runAccountAction(async () => {
          await invoke("remove_skin");
          setSkinRefreshKey((key) => key + 1);
          setStatus("Selected skin removed.");
        })}
        onSetSkinVariant={(variant) => runAccountAction(async () => {
          await invoke("set_skin_variant", { variant });
          setLauncher((current) => current && { ...current, skin_variant: variant });
        })}
        onUploadSkin={() => runAccountAction(async () => {
          setUploadingSkin(true);
          try {
            await invoke("upload_selected_skin");
          } catch (reason) {
            setUploadingSkin(false);
            throw reason;
          }
        })}
        onSaveClientId={async (clientId) => {
          await runAccountAction(async () => {
            await invoke("set_auth_client_id", { clientId });
            setLauncher((current) => current && { ...current, client_id: clientId });
            setStatus("Microsoft application ID saved.");
          });
        }}
        onSetProfile={async (username) => {
          await runAccountAction(async () => {
            await invoke("set_offline_profile", { username });
            setLauncher(await invoke<LauncherState>("get_launcher_state"));
            setStatus(`Using offline profile ${username}.`);
          });
        }}
        onSignIn={async () => {
          await runAccountAction(async () => {
            await invoke("start_microsoft_login");
          });
        }}
        onSignOut={async () => {
          await runAccountAction(async () => {
            await invoke("sign_out");
            setLauncher(await invoke<LauncherState>("get_launcher_state"));
            setStatus("Signed out of Microsoft.");
            setSkinRefreshKey((key) => key + 1);
          });
        }}
      />
    );
    const Icon = pageIcons[page as keyof typeof pageIcons];
    return (
      <div className="mx-auto max-w-3xl">
        <h1 className="text-2xl font-semibold tracking-tight text-white">{page}</h1>
        <section className="settings-group mt-6 flex items-start gap-4 p-6">
          <div className="grid h-10 w-10 shrink-0 place-items-center rounded-xl bg-indigo-400/10 text-indigo-300"><Icon size={18} /></div>
          <div>
            <h2 className="text-sm font-semibold text-slate-100">{page} workspace</h2>
            <p className="mt-1.5 text-xs leading-5 text-slate-400">This view is ready to connect to the existing Rust {page.toLowerCase()} commands. The Home and Settings redesign is active.</p>
          </div>
        </section>
      </div>
    );
  };

  return (
    <main className="app-shell flex h-screen overflow-hidden text-slate-100">
      <Sidebar activePage={page} onNavigate={navigate} username={launcher.username} authenticated={launcher.authenticated} />
      <section className="min-w-0 flex-1 overflow-y-auto">
        <header className="sticky top-0 z-20 flex h-[58px] items-center justify-between border-b border-white/[0.06] bg-[#111318]/75 px-8 backdrop-blur-xl">
          <div className="text-[11px] font-medium text-slate-500">MApple <span className="px-1.5 text-slate-700">/</span> <span className="text-slate-300">{page}</span></div>
          <div className="text-[11px] text-slate-500">{status}</div>
        </header>
        <div className="mx-auto max-w-[1240px] px-8 py-7">
          <AnimatePresence mode="wait" initial={false}>
            <motion.div
              key={page}
              initial={{ opacity: 0, y: 8 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, y: -4 }}
              transition={{ duration: 0.18, ease: "easeOut" }}
            >
              {renderPage()}
            </motion.div>
          </AnimatePresence>
        </div>
      </section>
      <AnimatePresence>
        {error && <motion.div initial={{ opacity: 0, y: 8 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: 8 }} className="fixed bottom-5 right-5 z-40 flex max-w-lg items-start gap-3 rounded-xl border border-rose-300/15 bg-[#272027] px-4 py-3 text-xs text-rose-100 shadow-2xl">
          <AlertCircle size={16} className="mt-0.5 shrink-0 text-rose-300" /><span>{error}</span><button aria-label="Dismiss error" onClick={() => setError("")}><X size={14} /></button>
        </motion.div>}
      </AnimatePresence>
    </main>
  );
}
