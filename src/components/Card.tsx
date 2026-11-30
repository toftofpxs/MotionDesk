export function Card({ className = "", children }: { className?: string; children: React.ReactNode }) {
  return <section className={`rounded-2xl border border-white/5 bg-ink-850 p-5 ${className}`}>{children}</section>;
}

export function Segmented<T extends string>(props: {
  value: T;
  options: { value: T; label: string }[];
  onChange: (v: T) => void;
  disabled?: boolean;
}) {
  return (
    <div className="inline-flex rounded-lg bg-ink-800 p-1">
      {props.options.map((o) => (
        <button
          key={o.value}
          disabled={props.disabled}
          onClick={() => props.onChange(o.value)}
          className={`rounded-md px-3 py-1.5 text-xs font-medium transition-colors disabled:opacity-40 ${
            props.value === o.value ? "bg-accent-500 text-white shadow" : "text-ink-300 hover:text-ink-100"
          }`}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}
