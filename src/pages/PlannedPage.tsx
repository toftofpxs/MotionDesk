import { Construction } from "lucide-react";

/** Section prévue dans une phase ultérieure : aucune donnée fictive n'est affichée. */
export function PlannedPage({ title, phase, description }: { title: string; phase: number; description: string }) {
  return (
    <div className="mx-auto flex max-w-4xl flex-col gap-5 p-8 animate-fade-in">
      <h1 className="text-2xl font-semibold tracking-tight">{title}</h1>
      <div className="flex flex-col items-center gap-3 rounded-2xl border border-white/5 bg-ink-850 py-16 text-center">
        <Construction className="text-ink-400" />
        <p className="font-medium">Disponible en phase {phase}</p>
        <p className="max-w-md text-sm text-ink-400">{description}</p>
      </div>
    </div>
  );
}
