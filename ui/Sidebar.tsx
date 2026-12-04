import { motion } from "framer-motion";
import appIcon from "../icons/app-icon.png";
import {
  Blocks,
  Boxes,
  CircleUserRound,
  Compass,
  Gamepad2,
  Layers3,
  Settings as SettingsIcon,
  UsersRound,
} from "lucide-react";
import type { Page } from "./types";

const navigation = [
  { name: "Home", icon: Gamepad2 },
  { name: "Versions", icon: Layers3 },
  { name: "Mods", icon: Blocks },
  { name: "Modpacks", icon: Boxes },
  { name: "Servers", icon: Compass },
  { name: "Accounts", icon: UsersRound },
  { name: "Settings", icon: SettingsIcon },
] as const;

interface SidebarProps {
  activePage: Page;
  onNavigate: (page: Page) => void;
  username: string;
  authenticated: boolean;
}

function Avatar() {
  return <div className="voxel-avatar" aria-hidden="true"><i /><i /><i /><i /></div>;
}

export default function Sidebar({
  activePage,
  onNavigate,
  username,
  authenticated,
}: SidebarProps) {
  return (
    <aside className="sidebar flex h-full w-[248px] shrink-0 flex-col border-r border-white/10 px-4 pb-4 pt-7 backdrop-blur-2xl">
      <div className="mb-9 flex items-center gap-3 px-2">
        <img src={appIcon} className="brand-mark" alt="" />
        <div>
          <div className="text-[15px] font-semibold tracking-tight text-white">MApple</div>
          <div className="mt-0.5 text-[9px] font-semibold tracking-[0.18em] text-slate-500">JAVA LAUNCHER</div>
        </div>
      </div>

      <div className="mb-2 px-3 text-[10px] font-semibold tracking-[0.16em] text-slate-500">LIBRARY</div>
      <nav className="space-y-1">
        {navigation.slice(0, 5).map(({ name, icon: Icon }) => (
          <motion.button
            key={name}
            className={`nav-item ${activePage === name ? "text-white" : "text-slate-400 hover:text-slate-100"}`}
            onClick={() => onNavigate(name)}
            whileHover={{ x: 2 }}
            whileTap={{ scale: 0.98 }}
          >
            {activePage === name && <motion.span className="nav-active" layoutId="sidebar-active" transition={{ type: "spring", stiffness: 420, damping: 34 }} />}
            <Icon size={17} strokeWidth={1.8} /><span>{name}</span>
          </motion.button>
        ))}
      </nav>

      <div className="mb-2 mt-8 px-3 text-[10px] font-semibold tracking-[0.16em] text-slate-500">PREFERENCES</div>
      <nav className="space-y-1">
        {navigation.slice(5).map(({ name, icon: Icon }) => (
          <motion.button
            key={name}
            className={`nav-item ${activePage === name ? "text-white" : "text-slate-400 hover:text-slate-100"}`}
            onClick={() => onNavigate(name)}
            whileHover={{ x: 2 }}
            whileTap={{ scale: 0.98 }}
          >
            {activePage === name && <motion.span className="nav-active" layoutId="sidebar-active" transition={{ type: "spring", stiffness: 420, damping: 34 }} />}
            <Icon size={17} strokeWidth={1.8} /><span>{name}</span>
          </motion.button>
        ))}
      </nav>

      <motion.button whileTap={{ scale: 0.98 }} onClick={() => onNavigate("Accounts")} className="mt-auto rounded-2xl border border-white/[0.08] bg-white/[0.035] p-3 text-left transition hover:bg-white/[0.06]">
        <div className="flex items-center gap-3">
          <Avatar />
          <div className="min-w-0 flex-1">
            <div className="truncate text-[13px] font-medium text-slate-100">{username || "Player"}</div>
            <div className="mt-1 flex items-center gap-1.5 text-[10px] text-slate-500">
              <span className={`h-1.5 w-1.5 rounded-full ${authenticated ? "bg-emerald-400" : "bg-slate-500"}`} />
              {authenticated ? "Microsoft account" : "Offline profile"}
            </div>
          </div>
          <CircleUserRound size={16} className="text-slate-500" />
        </div>
      </motion.button>
      <div className="mt-3 px-1 text-[10px] text-slate-600">MApple Launcher · 0.1.1</div>
    </aside>
  );
}
