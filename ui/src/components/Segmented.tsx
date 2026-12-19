import clsx from "clsx";
import type { ReactNode } from "react";

export interface Choice<T> {
  value: T;
  label: string;
  icon?: ReactNode;
}

export function Segmented<T>({
  choices,
  value,
  onChange,
}: {
  choices: readonly Choice<T>[];
  value: T;
  onChange: (value: T) => void;
}) {
  return (
    <div className="flex w-fit rounded-md border border-line p-0.5 max-md:w-full">
      {choices.map((c) => (
        <button
          key={c.label}
          onClick={() => onChange(c.value)}
          aria-pressed={value === c.value}
          className={clsx(
            "flex h-7 items-center justify-center gap-1.5 rounded px-3 text-[13px] max-md:flex-1 pointer-coarse:h-10 pointer-coarse:text-[14px]",
            value === c.value ? "bg-selected font-medium text-fg" : "text-muted hover:text-fg",
          )}
        >
          {c.icon}
          {c.label}
        </button>
      ))}
    </div>
  );
}
