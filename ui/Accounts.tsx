import { motion } from "framer-motion";
import { ImagePlus, KeyRound, LogIn, LogOut, Trash2, Upload, UserRound } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { LauncherState } from "./types";

interface Props {
  state: LauncherState;
  onSaveClientId: (clientId: string) => Promise<void>;
  onSetProfile: (username: string) => Promise<void>;
  onSignIn: () => Promise<void>;
  onSignOut: () => Promise<void>;
  onLoadSkin: () => Promise<{ bytes: number[] | null; local: boolean }>;
  onChooseSkin: (bytes: number[]) => Promise<void>;
  onRemoveSkin: () => Promise<void>;
  onSetSkinVariant: (variant: "classic" | "slim") => Promise<void>;
  onUploadSkin: () => Promise<void>;
  authCode?: string;
  status: string;
  skinRefreshKey: number;
  uploadingSkin: boolean;
}

export default function Accounts({
  state,
  onSaveClientId,
  onSetProfile,
  onSignIn,
  onSignOut,
  onLoadSkin,
  onChooseSkin,
  onRemoveSkin,
  onSetSkinVariant,
  onUploadSkin,
  authCode,
  status,
  skinRefreshKey,
  uploadingSkin,
}: Props) {
  const [clientId, setClientId] = useState(state.client_id);
  const [profile, setProfile] = useState(state.authenticated ? "" : state.username);
  const [skinUrl, setSkinUrl] = useState("");
  const [localSkin, setLocalSkin] = useState(false);
  const [loadingSkin, setLoadingSkin] = useState(false);
  const [skinError, setSkinError] = useState("");
  const fileInput = useRef<HTMLInputElement>(null);

  useEffect(() => {
    let active = true;
    let previewUrl = "";
    setLoadingSkin(true);
    void onLoadSkin()
      .then((bytes) => {
        if (!active) return;
        setLocalSkin(bytes.local);
        if (bytes.bytes) {
          previewUrl = URL.createObjectURL(new Blob([new Uint8Array(bytes.bytes).buffer], { type: "image/png" }));
          setSkinUrl(previewUrl);
        } else {
          setSkinUrl("");
        }
      })
      .catch((error: unknown) => {
        if (active) {
          setSkinUrl("");
          setSkinError(error instanceof Error ? error.message : String(error));
        }
      })
      .finally(() => active && setLoadingSkin(false));
    return () => {
      active = false;
      if (previewUrl) URL.revokeObjectURL(previewUrl);
    };
  }, [onLoadSkin, skinRefreshKey, state.username]);

  const chooseSkin = async (file?: File) => {
    if (!file) return;
    if (file.type !== "image/png" || file.size > 2 * 1024 * 1024) {
      setSkinError("Choose a PNG skin smaller than 2 MB.");
      return;
    }
    setSkinError("");
    try {
      await onChooseSkin(Array.from(new Uint8Array(await file.arrayBuffer())));
    } catch (error) {
      setSkinError(error instanceof Error ? error.message : String(error));
    }
  };

  return (
    <div className="mx-auto max-w-2xl">
      <div className="mb-6">
        <h1 className="text-2xl font-semibold tracking-tight text-white">Accounts</h1>
        <p className="mt-1.5 text-sm text-slate-400">Manage your Minecraft profile and player skin.</p>
      </div>

      <section className="settings-group">
        <div className="settings-heading"><UserRound size={16} /> Active account</div>
        <div className="settings-row account-row">
          <div className="min-w-0">
            <div className="text-sm font-medium text-slate-200">{state.username}</div>
            <div className="mt-1 text-xs text-slate-500">{state.authenticated ? "Minecraft ownership verified" : "Offline profile · single-player only"}</div>
          </div>
          {state.authenticated && <motion.button whileTap={{ scale: 0.98 }} className="secondary-button" onClick={onSignOut}><LogOut size={14} /> Sign out</motion.button>}
        </div>
        {!state.authenticated && (
          <div className="settings-row account-profile-row border-t border-white/[0.06]">
            <label htmlFor="offline-profile" className="text-xs font-medium text-slate-300">Offline username</label>
            <div className="flex min-w-0 gap-2">
              <input id="offline-profile" value={profile} onChange={(event) => setProfile(event.target.value)} className="field-input min-w-0 flex-1" maxLength={16} />
              <motion.button whileTap={{ scale: 0.98 }} className="secondary-button" onClick={() => void onSetProfile(profile)}>Use profile</motion.button>
            </div>
            <p className="text-[11px] leading-5 text-slate-500">3–16 letters, numbers, or underscores. Offline profiles cannot join authenticated online servers.</p>
          </div>
        )}
      </section>

      <section className="settings-group mt-4">
        <div className="settings-heading"><ImagePlus size={16} /> Player skin</div>
        <div className="skin-settings-row">
          <div className="skin-preview-wrap">
            {skinUrl ? <div className="skin-face" role="img" aria-label={`${state.username}'s Minecraft skin`} style={{ backgroundImage: `url("${skinUrl}")` }} /> : <div className="skin-placeholder"><UserRound size={25} /></div>}
            <div className="min-w-0">
              <div className="text-xs font-medium text-slate-200">{skinUrl ? "Skin selected" : loadingSkin ? "Loading skin…" : "No skin selected"}</div>
              <div className="mt-1 text-[11px] leading-5 text-slate-500">PNG, 64 × 64 pixels, maximum 2 MB.</div>
            </div>
          </div>
          <input
            ref={fileInput}
            className="hidden"
            type="file"
            accept="image/png,.png"
            onChange={(event) => {
              void chooseSkin(event.target.files?.[0]);
              event.target.value = "";
            }}
          />
          <div className="skin-actions">
            <motion.button whileTap={{ scale: 0.98 }} className="secondary-button" onClick={() => fileInput.current?.click()}><ImagePlus size={14} /> Choose PNG</motion.button>
            {localSkin && <motion.button whileTap={{ scale: 0.98 }} className="secondary-button" onClick={onRemoveSkin}><Trash2 size={14} /> Remove</motion.button>}
          </div>
          {state.authenticated && (
            <div className="skin-upload-row">
              <label htmlFor="skin-model" className="text-xs text-slate-400">Model</label>
              <select id="skin-model" value={state.skin_variant} onChange={(event) => void onSetSkinVariant(event.target.value as "classic" | "slim")} className="field-input">
                <option value="classic">Steve · Classic</option>
                <option value="slim">Alex · Slim</option>
              </select>
              <motion.button whileTap={{ scale: 0.98 }} disabled={!localSkin || uploadingSkin} className="secondary-button skin-upload-button" onClick={onUploadSkin}>
                <Upload size={14} /> {uploadingSkin ? "Uploading…" : "Upload to Minecraft"}
              </motion.button>
            </div>
          )}
          <p className="text-[11px] leading-5 text-slate-500">
            {state.authenticated
              ? "Choosing a PNG only previews it. It changes your official Minecraft skin only after you press Upload."
              : "The skin is saved for this offline profile and appears in single-player when using Fabric."}
          </p>
          {skinError && <p className="text-xs text-rose-300">{skinError}</p>}
        </div>
      </section>

      {!state.authenticated && <section className="settings-group mt-4">
        <div className="settings-heading"><KeyRound size={16} /> Microsoft account</div>
        <div className="account-form">
          <div>
            <label htmlFor="client-id" className="text-xs font-medium text-slate-300">Application (client) ID</label>
            <p className="mt-1 text-xs leading-5 text-slate-500">Register a public-client app for personal Microsoft accounts, then paste its client ID here.</p>
          </div>
          <div className="account-client-row">
            <input id="client-id" value={clientId} onChange={(event) => setClientId(event.target.value)} className="field-input min-w-0 flex-1" placeholder="00000000-0000-0000-0000-000000000000" />
            <motion.button whileTap={{ scale: 0.98 }} className="secondary-button" onClick={() => void onSaveClientId(clientId)}>Save ID</motion.button>
          </div>
          {authCode && <div className="rounded-xl border border-indigo-300/15 bg-indigo-300/[0.06] p-3 text-xs text-slate-300">Enter code <strong className="font-mono text-white">{authCode}</strong> in the Microsoft device sign-in page.</div>}
          <div className="account-login-row">
            <span className="min-w-0 text-xs leading-5 text-slate-500">{status}</span>
            <motion.button whileTap={{ scale: 0.98 }} onClick={onSignIn} className="secondary-button account-login-button"><LogIn size={14} /> Continue with Microsoft</motion.button>
          </div>
        </div>
      </section>}
    </div>
  );
}
