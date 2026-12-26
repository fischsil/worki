import clsx from "clsx";
import { Check } from "lucide-react";
import { type KeyboardEvent, useRef, useState } from "react";
import { createPortal } from "react-dom";

import { useNarrow } from "../lib/narrow";
import { Input, Select } from "./ui";

export const chip =
  "h-7 cursor-pointer appearance-none rounded-full border-0 bg-accent/12 px-2.5 text-[13px] font-medium text-accent focus:outline-none focus:ring-1 focus:ring-accent";

type Suggestion = { value: string; label?: string };

/** Free text with suggestions: an agent may take models it doesn't list. Typed text counts once the field is left. */
export function ChipInput(props: ChipInputProps) {
  return useNarrow() ? <SuggestionSelect {...props} /> : <Chip {...props} />;
}

interface ChipInputProps {
  value: string;
  onChange: (v: string) => void;
  placeholder: string;
  label: string;
  options: Suggestion[];
  className?: string;
}

const OTHER = " other";

/** On a phone: the system's picker, with a text field only for something it doesn't list. */
function SuggestionSelect({ value, onChange, placeholder, label, options }: Omit<ChipInputProps, "className">) {
  const [typing, setTyping] = useState(false);
  if (typing || options.length === 0)
    return (
      <Input
        aria-label={label}
        key={value}
        defaultValue={value}
        placeholder={placeholder}
        onBlur={(e) => {
          const typed = e.target.value.trim();
          if (typed !== value) onChange(typed);
          setTyping(false);
        }}
      />
    );
  const unknown = value && !options.some((o) => o.value === value);
  return (
    <Select
      aria-label={label}
      className="h-8 w-full"
      value={value}
      onChange={(e) => (e.target.value === OTHER ? setTyping(true) : onChange(e.target.value))}
    >
      <option value="">{placeholder}</option>
      {unknown && <option value={value}>{value}</option>}
      {options.map((o) => (
        <option key={o.value} value={o.value}>
          {o.label ?? o.value}
        </option>
      ))}
      <option value={OTHER}>Other…</option>
    </Select>
  );
}

function Chip({ value: saved, onChange, placeholder, label, options: all, className }: ChipInputProps) {
  const input = useRef<HTMLInputElement>(null);
  const [at, setAt] = useState<DOMRect | null>(null);
  const [cursor, setCursor] = useState(0);
  const [draft, setDraft] = useState<string | null>(null);
  const value = draft ?? saved;
  const query = value.trim().toLowerCase();
  const picked = all.some((o) => o.value === value);
  const shown = picked || !query ? all : all.filter((o) => `${o.value} ${o.label ?? ""}`.toLowerCase().includes(query));
  const chars = Math.min(Math.max((value || placeholder).length, 6), 40);

  const pick = (v: string) => {
    onChange(v);
    setDraft(null);
    setAt(null);
  };
  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (!at || shown.length === 0) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      setCursor((c) => (c + (e.key === "ArrowDown" ? 1 : shown.length - 1)) % shown.length);
    } else if (e.key === "Enter") {
      e.preventDefault();
      pick(shown[Math.min(cursor, shown.length - 1)].value);
    } else if (e.key === "Escape") {
      e.stopPropagation();
      setAt(null);
    }
  };

  return (
    <>
      <input
        ref={input}
        value={value}
        onChange={(e) => {
          setDraft(e.target.value);
          setCursor(0);
        }}
        onFocus={() => setAt(input.current?.getBoundingClientRect() ?? null)}
        onBlur={() => (draft === null ? setAt(null) : pick(draft.trim()))}
        onKeyDown={onKeyDown}
        placeholder={placeholder}
        aria-label={label}
        spellCheck={false}
        className={className ?? clsx(chip, "placeholder:text-accent/60")}
        style={className ? undefined : { width: `calc(${chars}ch + 2.5rem)` }}
      />
      {at &&
        shown.length > 0 &&
        createPortal(
          <div
            role="listbox"
            aria-label={label}
            className="fixed z-[60] max-h-64 overflow-y-auto rounded-lg border border-line bg-elevated p-1 text-[13px] shadow-xl"
            style={{ left: at.left, top: at.bottom + 4, minWidth: Math.max(at.width, 260) }}
          >
            {shown.map((o, i) => (
              <button
                key={o.value}
                role="option"
                aria-selected={o.value === saved}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => pick(o.value)}
                onMouseEnter={() => setCursor(i)}
                className={clsx(
                  "flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left",
                  i === cursor && "bg-selected",
                )}
              >
                <Check size={13} className={clsx("shrink-0 text-accent", o.value !== saved && "invisible")} />
                <span className="truncate">{o.label ?? o.value}</span>
                {o.label && o.label !== o.value && <span className="ml-auto pl-3 font-mono text-[11px] text-faint">{o.value}</span>}
              </button>
            ))}
          </div>,
          document.body,
        )}
    </>
  );
}
