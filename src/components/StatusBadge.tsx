import type { EngineStatus } from "../types/engine";

const COLORS: Record<EngineStatus, string> = {
  idle: "bg-ink-400",
  playing: "bg-emerald-400",
  paused: "bg-amber-400",
  suspended: "bg-sky-400",
  error: "bg-red-500",
};

export function StatusDot({ status }: { status: EngineStatus }) {
  return (
    <span className="relative flex size-2">
      {status === "playing" && <span className="absolute inline-flex size-full animate-ping rounded-full bg-emerald-400 opacity-60" />}
      <span className={`relative inline-flex size-2 rounded-full ${COLORS[status]}`} />
    </span>
  );
}
