import { motion } from "framer-motion";
import {
  ArrowUpRight,
  Blocks,
  Check,
  ChevronRight,
  CirclePlay,
  Cpu,
  Download,
  Gamepad2,
  Layers3,
  LoaderCircle,
  Sparkles,
} from "lucide-react";
import type { ReactNode } from "react";
import type { Page } from "./types";

interface HomeProps {
  username: string;
  version: string;
  launchMode: string;
  memoryMb: number;
  status: string;
  starting: boolean;
  onPlay: () => void;
  onNavigate: (page: Page) => void;
}

export default function Home({
  username,
  version,
  launchMode,
  memoryMb,
  status,
  starting,
  onPlay,
  onNavigate,
}: HomeProps) {
  return (
    <div className="space-y-6">
      <section className="hero relative flex min-h-[330px] items-end overflow-hidden rounded-3xl border border-white/[0.09] p-8 shadow-2xl shadow-black/20">
        <div className="hero-sky" />
        <div className="hero-mountain hero-mountain-back" />
        <div className="hero-mountain hero-mountain-front" />
        <div className="hero-ground" />
        <div className="relative z-10 w-full">
          <div className="mb-4 inline-flex items-center gap-2 rounded-full border border-emerald-300/20 bg-emerald-300/[0.09] px-3 py-1.5 text-[11px] font-medium text-emerald-200">
            <span className="h-1.5 w-1.5 rounded-full bg-emerald-300 shadow-[0_0_10px_#6ee7b7]" />
            Ready to play
          </div>
          <h1 className="max-w-xl text-4xl font-semibold tracking-[-0.04em] text-white sm:text-[42px]">
            Your next world<br />is one click away.
          </h1>
          <div className="mt-5 flex flex-wrap items-center gap-x-5 gap-y-2 text-xs text-slate-300/80">
            <span className="inline-flex items-center gap-2"><Layers3 size={14} /> {version} · {launchMode}</span>
            <span className="inline-flex items-center gap-2"><Cpu size={14} /> {(memoryMb / 1024).toFixed(1)} GB allocated</span>
            <span className="inline-flex items-center gap-2"><Gamepad2 size={14} /> Playing as {username}</span>
          </div>
          <div className="mt-6 flex items-center gap-4">
            <motion.button
              whileHover={{ scale: 1.025, y: -1 }}
              whileTap={{ scale: 0.98 }}
              onClick={onPlay}
              disabled={starting}
              className="inline-flex h-12 items-center gap-2.5 rounded-xl bg-indigo-500 px-5 text-sm font-semibold text-white shadow-lg shadow-indigo-950/40 transition-colors hover:bg-indigo-400 disabled:cursor-wait disabled:opacity-80"
            >
              {starting ? <LoaderCircle size={17} className="animate-spin" /> : <CirclePlay size={18} />}
              {starting ? "Preparing Minecraft…" : "Play Minecraft"}
            </motion.button>
            <span className="max-w-[290px] truncate text-xs text-slate-300/60" title={status}>{status}</span>
          </div>
        </div>
      </section>

      <div className="grid gap-6 lg:grid-cols-[1fr_1.2fr]">
        <section>
          <div className="mb-3 flex items-center justify-between">
            <h2 className="text-sm font-semibold text-slate-100">Quick actions</h2>
            <span className="text-[11px] text-slate-500">Your launcher, your way</span>
          </div>
          <div className="grid grid-cols-2 gap-3">
            <ActionCard icon={<Layers3 size={18} />} title="Instances" description="Choose a version" onClick={() => onNavigate("Versions")} />
            <ActionCard icon={<Blocks size={18} />} title="Explore mods" description="Find your next favorite" onClick={() => onNavigate("Mods")} />
          </div>
        </section>

        <section className="spotlight-card relative overflow-hidden rounded-2xl border border-white/[0.08] p-5 shadow-xl shadow-black/10">
          <div className="absolute -right-7 -top-10 h-40 w-40 rounded-full bg-violet-500/15 blur-3xl" />
          <div className="relative flex h-full flex-col">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2 text-[11px] font-semibold uppercase tracking-[0.14em] text-violet-200"><Sparkles size={14} /> Modrinth spotlight</div>
              <span className="rounded-full border border-white/10 bg-white/[0.04] px-2.5 py-1 text-[10px] text-slate-400">Community pick</span>
            </div>
            <div className="mt-5 flex items-start gap-3">
              <div className="grid h-11 w-11 shrink-0 place-items-center rounded-xl bg-gradient-to-br from-sky-400/20 to-violet-400/20 text-sky-200"><Download size={19} /></div>
              <div>
                <h3 className="text-base font-semibold text-white">Sodium</h3>
                <p className="mt-1 max-w-md text-xs leading-5 text-slate-400">A rendering optimization mod for a smoother, faster Minecraft experience.</p>
              </div>
            </div>
            <div className="mt-auto flex items-center justify-between pt-5">
              <div className="flex items-center gap-1.5 text-[11px] text-slate-500"><Check size={13} className="text-emerald-400" /> Popular with Fabric players</div>
              <motion.button whileHover={{ x: 2 }} whileTap={{ scale: 0.98 }} onClick={() => onNavigate("Mods")} className="inline-flex items-center gap-1 text-xs font-medium text-sky-300 hover:text-sky-200">
                Browse mods <ArrowUpRight size={14} />
              </motion.button>
            </div>
          </div>
        </section>
      </div>

      <motion.button whileTap={{ scale: 0.98 }} onClick={() => onNavigate("Versions")} className="flex w-full items-center justify-between rounded-xl border border-white/[0.06] bg-white/[0.02] px-4 py-3 text-xs text-slate-400 transition hover:bg-white/[0.045] hover:text-slate-200">
        <span className="inline-flex items-center gap-2"><Gamepad2 size={14} /> Need a different world? Manage your installations</span><ChevronRight size={15} />
      </motion.button>
    </div>
  );
}

function ActionCard({ icon, title, description, onClick }: { icon: ReactNode; title: string; description: string; onClick: () => void }) {
  return (
    <motion.button whileHover={{ y: -2 }} whileTap={{ scale: 0.98 }} onClick={onClick} className="interactive-card rounded-2xl border border-white/[0.08] bg-white/[0.035] p-4 text-left shadow-lg shadow-black/10 transition-colors hover:bg-white/[0.06]">
      <div className="mb-5 grid h-9 w-9 place-items-center rounded-xl bg-indigo-400/10 text-indigo-300">{icon}</div>
      <div className="flex items-center justify-between">
        <div><div className="text-sm font-medium text-slate-100">{title}</div><div className="mt-1 text-[11px] text-slate-500">{description}</div></div>
        <ChevronRight size={15} className="text-slate-600" />
      </div>
    </motion.button>
  );
}
