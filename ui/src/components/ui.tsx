import clsx from "clsx";
import { useBackCloses } from "../lib/back";
import { createPortal } from "react-dom";
import { Check, Info, Star, Users, X } from "lucide-react";
import {
  type ButtonHTMLAttributes,
  type InputHTMLAttributes,
  type ReactNode,
  type RefObject,
  type SelectHTMLAttributes,
  type ComponentProps,
  createContext,
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";

import { kbd } from "../lib/platform";
import type { LogLine } from "../lib/api";

/**
 * Inside a page (the Settings window) a `Dialog` renders as a plain section: title as heading,
 * body, then its buttons at the bottom; no overlay, no Escape handling.
 */
export const EmbeddedDialog = createContext(false);

type Variant = "primary" | "secondary" | "ghost" | "danger";

export function Button({
  variant = "secondary",
  className,
  ...props
}: ComponentProps<"button"> & { variant?: Variant }) {
  return (
    <button
      {...props}
      className={clsx(
        "inline-flex h-7 items-center justify-center gap-1.5 rounded-md px-3 text-[13px] font-medium transition-colors disabled:opacity-40 pointer-coarse:h-11 pointer-coarse:px-5 pointer-coarse:text-[16px]",
        variant === "primary" && "bg-accent text-accent-fg hover:brightness-110",
        variant === "secondary" && "border border-line bg-elevated text-fg shadow-xs hover:bg-hover",
        variant === "ghost" && "text-muted hover:bg-hover hover:text-fg",
        variant === "danger" && "bg-removed text-white hover:brightness-110",
        className,
      )}
    />
  );
}

export function IconButton({
  className,
  label,
  ...props
}: ButtonHTMLAttributes<HTMLButtonElement> & { label: string }) {
  return (
    <button
      {...props}
      title={label}
      aria-label={label}
      className={clsx(
        "inline-flex size-6 shrink-0 items-center justify-center rounded-md text-muted transition-colors hover:bg-hover hover:text-fg pointer-coarse:size-11",
        className,
      )}
    />
  );
}

export const fieldClass =
  "w-full rounded-md border border-line bg-panel px-2.5 text-[13px] text-fg placeholder:text-faint focus:border-accent focus:outline-none";

export function Input({ className, ...props }: InputHTMLAttributes<HTMLInputElement>) {
  return <input {...props} spellCheck={false} autoCorrect="off" className={clsx(fieldClass, "h-8", className)} />;
}

/** `maxRows` makes it grow with its text from `rows` up to that many lines, then scroll. */
export function Textarea({
  className,
  maxRows,
  ref: outer,
  ...props
}: ComponentProps<"textarea"> & { maxRows?: number }) {
  const ref = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !maxRows) return;
    const style = getComputedStyle(el);
    const line = parseFloat(style.lineHeight) || 16;
    const chrome =
      parseFloat(style.paddingTop) + parseFloat(style.paddingBottom) + parseFloat(style.borderTopWidth) * 2;
    const max = line * maxRows + chrome;
    el.style.height = "auto";
    const wanted = el.scrollHeight + parseFloat(style.borderTopWidth) * 2;
    el.style.height = `${Math.min(wanted, max)}px`;
    el.style.overflowY = wanted > max ? "auto" : "hidden";
  }, [props.value, maxRows]);
  return (
    <textarea
      ref={(el) => {
        ref.current = el;
        if (typeof outer === "function") outer(el);
        else if (outer) outer.current = el;
      }}
      {...props}
      spellCheck={false}
      className={clsx(fieldClass, "py-2 font-mono text-xs", maxRows && "resize-none", className)}
    />
  );
}

export function Select({ className, ...props }: SelectHTMLAttributes<HTMLSelectElement>) {
  return (
    <select
      {...props}
      className={clsx("rounded-md border border-line bg-panel px-2 focus:border-accent focus:outline-none", className)}
    />
  );
}

/** An info icon that shows `children` in a popup below it when clicked. A click outside or Escape
 * closes it. */
export function InfoTip({ children }: { children: ReactNode }) {
  const icon = useRef<HTMLButtonElement>(null);
  const popup = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState<{ top: number; left: number } | null>(null);

  function toggle() {
    if (at) return setAt(null);
    const r = icon.current?.getBoundingClientRect();
    if (!r) return;
    const width = 320;
    setAt({ top: r.bottom + 6, left: Math.max(8, Math.min(r.left - 8, window.innerWidth - width - 8)) });
  }

  useEffect(() => {
    if (!at) return;
    const inside = (t: EventTarget | null) =>
      icon.current?.contains(t as Node) || popup.current?.contains(t as Node);
    const click = (e: MouseEvent) => !inside(e.target) && setAt(null);
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.stopImmediatePropagation();
      setAt(null);
    };
    const scroll = (e: Event) => !popup.current?.contains(e.target as Node) && setAt(null);
    window.addEventListener("mousedown", click);
    window.addEventListener("keydown", esc, true);
    window.addEventListener("scroll", scroll, true);
    return () => {
      window.removeEventListener("mousedown", click);
      window.removeEventListener("keydown", esc, true);
      window.removeEventListener("scroll", scroll, true);
    };
  }, [at]);

  return (
    <>
      <button
        ref={icon}
        type="button"
        aria-label="More information"
        aria-expanded={!!at}
        onClick={(e) => {
          e.preventDefault();
          e.stopPropagation();
          toggle();
        }}
        className={clsx(
          "inline-flex size-4 shrink-0 items-center justify-center rounded-full hover:text-fg",
          at ? "text-accent" : "text-faint",
        )}
      >
        <Info size={13} />
      </button>
      {at &&
        createPortal(
          <div
            ref={popup}
            role="dialog"
            aria-label="More information"
            style={{ top: at.top, left: at.left }}
            className="fixed z-[60] w-80 rounded-lg border border-line bg-elevated px-3 py-2 text-[13px] leading-relaxed font-normal text-muted shadow-lg"
          >
            {children}
          </div>,
          document.body,
        )}
    </>
  );
}

export function InfoText({ children }: { children: ReactNode }) {
  return <span className="block text-[13px] leading-relaxed text-faint">{children}</span>;
}

/** A labelled control. `hint` explains it in a popup on its info icon; `note` is always shown, for
 * what the person needs to see (an error, a consequence of the current choice). */
export function Field({
  label,
  hint,
  note,
  children,
}: {
  label: ReactNode;
  hint?: ReactNode;
  note?: ReactNode;
  children: ReactNode;
}) {
  return (
    <label className="flex flex-col gap-1.5">
      <span className="flex items-center gap-2 text-[13px] font-medium text-muted">
        {label}
        {hint && <InfoTip>{hint}</InfoTip>}
      </span>
      {children}
      {note && <InfoText>{note}</InfoText>}
    </label>
  );
}

/** A page's title, with what the page is for in a popup on its info icon. */
export function PageTitle({ title, info }: { title: string; info?: ReactNode }) {
  return (
    <h2 className="flex items-center gap-2 px-6 pt-5 pb-3 text-[15px] font-semibold">
      {title}
      {info && <InfoTip>{info}</InfoTip>}
    </h2>
  );
}

export function SettingsSection({ title, info, children }: { title: string; info?: ReactNode; children: ReactNode }) {
  return (
    <section aria-label={title} className="flex flex-col gap-4">
      <h2 className="flex items-center gap-2 pr-10 text-[15px] font-semibold">
        {title}
        {info && <InfoTip>{info}</InfoTip>}
      </h2>
      {children}
    </section>
  );
}

/** Marks something other projects or worktrees see too, such as a login or a folder. */
export function SharedBadge({ children }: { children: ReactNode }) {
  return (
    <span className="inline-flex items-center gap-1 rounded-full bg-warn/15 px-1.5 py-px text-[11px] font-medium text-warn">
      <Users size={10} />
      {children}
    </span>
  );
}

/** Related settings under a small heading; `boxed` sets them apart from the page's other groups. */
export function Group({
  title,
  icon,
  boxed,
  children,
}: {
  title: string;
  icon?: ReactNode;
  boxed?: boolean;
  children: ReactNode;
}) {
  return (
    <div className={clsx("flex flex-col gap-3", boxed && "rounded-lg border border-line p-4")}>
      <h3
        className={clsx(
          "flex items-center gap-2",
          boxed ? "text-[13px] font-semibold text-fg" : "text-[11px] font-semibold tracking-wide text-faint uppercase",
        )}
      >
        {icon}
        {title}
      </h3>
      {children}
    </div>
  );
}

/** A list in a bordered card under a header row with its title and an action, such as adding to it. */
export function ListCard({
  title,
  icon,
  action,
  children,
}: {
  title: ReactNode;
  icon?: ReactNode;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="flex flex-col divide-y divide-line rounded-lg border border-line">
      <div className="flex h-11 items-center justify-between gap-3 px-3">
        <h3 className="flex items-center gap-2 text-[13px] font-semibold text-fg">
          {icon}
          {title}
        </h3>
        {action}
      </div>
      {children}
    </div>
  );
}

export function Switch({
  checked,
  onChange,
  label,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  label: string;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      title={label}
      onClick={() => onChange(!checked)}
      className={clsx(
        "relative inline-flex h-4 w-7 shrink-0 items-center rounded-full transition-colors",
        checked ? "bg-accent" : "bg-faint/40",
      )}
    >
      <span
        className={clsx(
          "inline-block size-3 rounded-full bg-white shadow transition-transform",
          checked ? "translate-x-3.5" : "translate-x-0.5",
        )}
      />
    </button>
  );
}

export function Checkbox({
  checked,
  onChange,
  disabled,
  hint,
  children,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  disabled?: boolean;
  /** Explains the option in a popup on its info icon. */
  hint?: ReactNode;
  children: ReactNode;
}) {
  return (
    <label className={clsx("flex items-start gap-2 pointer-coarse:items-center pointer-coarse:py-1", disabled && "opacity-50")}>
      <input
        type="checkbox"
        className="mt-0.5 accent-[var(--accent)] pointer-coarse:mt-0 pointer-coarse:size-5"
        checked={checked}
        disabled={disabled}
        onChange={(e) => onChange(e.target.checked)}
      />
      <span className="inline-flex min-w-0 items-center gap-2">
        {children}
        {hint && <InfoTip>{hint}</InfoTip>}
      </span>
    </label>
  );
}

export function Dialog({
  title,
  info,
  onClose,
  children,
  footer,
  width = 460,
}: {
  title: string;
  /** What the dialog is for, in a popup next to its title in the Settings window. */
  info?: ReactNode;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
  width?: number;
}) {
  const embedded = useContext(EmbeddedDialog);
  useBackCloses(!embedded, onClose);
  useEffect(() => {
    if (embedded) return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose, embedded]);

  if (embedded) {
    return (
      <SettingsSection title={title} info={info}>
        {children}
        {footer && <div className="flex justify-end gap-2">{footer}</div>}
      </SettingsSection>
    );
  }

  return (
    <div
      data-overlay
      className="fixed inset-0 z-50 flex items-start justify-center bg-black/25 pt-[12vh] backdrop-blur-[1px]"
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <div
        role="dialog"
        aria-label={title}
        style={{ width }}
        className="flex max-h-[76vh] max-w-[calc(100vw-1.5rem)] flex-col overflow-hidden rounded-xl border border-line bg-elevated shadow-2xl"
      >
        <div className="flex items-center justify-between px-4 pt-3.5 pb-2">
          <h2 className="text-[14px] font-semibold">{title}</h2>
          <IconButton label="Close" onClick={onClose}>
            <X size={14} />
          </IconButton>
        </div>
        <div className="flex flex-col gap-4 overflow-y-auto px-4 pt-1 pb-4">{children}</div>
        {footer && <div className="flex justify-end gap-2 border-t border-line px-4 py-3">{footer}</div>}
      </div>
    </div>
  );
}

/** A dialog on top of the settings window: Escape closes only this one. */
export function NestedDialog(props: ComponentProps<typeof Dialog>) {
  return (
    <EmbeddedDialog.Provider value={false}>
      <div
        onKeyDown={(e) => {
          if (e.key !== "Escape") return;
          e.stopPropagation();
          props.onClose();
        }}
      >
        <Dialog {...props} />
      </div>
    </EmbeddedDialog.Provider>
  );
}

interface MenuItem {
  key?: string;
  label: string;
  icon?: ReactNode;
  checked?: boolean;
  danger?: boolean;
  detail?: ReactNode;
  onSelect: (e: { altKey: boolean }) => void;
}

/** Calls `onClose` on a click outside `ref` or on Escape, while `open`. */
export function useDismiss(ref: RefObject<HTMLElement | null>, open: boolean, onClose: () => void) {
  const latest = useRef(onClose);
  latest.current = onClose;
  useEffect(() => {
    if (!open) return;
    const click = (e: MouseEvent) => !ref.current?.contains(e.target as Node) && latest.current();
    const esc = (e: KeyboardEvent) => e.key === "Escape" && latest.current();
    window.addEventListener("mousedown", click);
    window.addEventListener("keydown", esc);
    return () => {
      window.removeEventListener("mousedown", click);
      window.removeEventListener("keydown", esc);
    };
  }, [ref, open]);
}

export function Menu({
  trigger,
  items,
  note,
}: {
  trigger: (open: () => void) => ReactNode;
  items: MenuItem[];
  note?: ReactNode;
}) {
  const [isOpen, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useDismiss(ref, isOpen, () => setOpen(false));

  return (
    <div ref={ref} className="relative" data-open={isOpen || undefined}>
      {trigger(() => setOpen((o) => !o))}
      {isOpen && (
        <div data-overlay className="absolute right-0 z-40 mt-1 min-w-48 rounded-lg border border-line bg-elevated p-1 shadow-xl">
          <MenuItems items={items} onDone={() => setOpen(false)} />
          {note && <div className="mt-1 border-t border-line px-2 pt-1.5 pb-1 text-[11px] text-faint">{note}</div>}
        </div>
      )}
    </div>
  );
}

function MenuItems({ items, onDone }: { items: MenuItem[]; onDone: () => void }) {
  return items.map((item) => (
    <button
      key={item.key ?? item.label}
      onClick={(e) => {
        e.stopPropagation();
        onDone();
        item.onSelect({ altKey: e.altKey });
      }}
      className={clsx(
        "flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[13px] hover:bg-accent hover:text-accent-fg",
        item.danger && "text-removed",
      )}
    >
      <span className="flex w-4 justify-center">{item.icon}</span>
      <span className="flex-1 whitespace-nowrap">{item.label}</span>
      {item.detail && <span className="shrink-0 text-[11px] opacity-60">{item.detail}</span>}
      {item.checked && <Check size={13} />}
    </button>
  ));
}

/** A menu at the pointer, for right-clicks. */
export function ContextMenu({ at, items, onClose }: { at: { x: number; y: number }; items: MenuItem[]; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState(at);
  const close = useRef(onClose);
  close.current = onClose;

  useLayoutEffect(() => {
    const r = ref.current?.getBoundingClientRect();
    if (!r) return;
    setPos({ x: Math.min(at.x, window.innerWidth - r.width - 4), y: Math.min(at.y, window.innerHeight - r.height - 4) });
  }, [at]);

  useEffect(() => {
    const dismiss = () => close.current();
    const outside = (e: MouseEvent) => !ref.current?.contains(e.target as Node) && dismiss();
    const esc = (e: KeyboardEvent) => e.key === "Escape" && dismiss();
    window.addEventListener("mousedown", outside);
    window.addEventListener("keydown", esc);
    window.addEventListener("blur", dismiss);
    window.addEventListener("scroll", dismiss, true);
    return () => {
      window.removeEventListener("mousedown", outside);
      window.removeEventListener("keydown", esc);
      window.removeEventListener("blur", dismiss);
      window.removeEventListener("scroll", dismiss, true);
    };
  }, []);

  return createPortal(
    <div
      ref={ref}
      data-overlay
      onClick={(e) => e.stopPropagation()}
      onContextMenu={(e) => e.preventDefault()}
      className="fixed z-50 min-w-48 rounded-lg border border-line bg-elevated p-1 shadow-xl"
      style={{ left: pos.x, top: pos.y }}
    >
      <MenuItems items={items} onDone={onClose} />
    </div>,
    document.body,
  );
}

/** An icon with a hover hint saying what it means. */
export function Hint({ title, className, children }: { title: string; className?: string; children: ReactNode }) {
  return (
    <span className={clsx("flex shrink-0", className)} title={title}>
      {children}
    </span>
  );
}

export function ErrorText({ children }: { children: ReactNode }) {
  if (!children) return null;
  return (
    <div className="selectable rounded-md border border-removed/30 bg-removed/10 px-3 py-2 text-xs whitespace-pre-wrap text-removed">
      {children}
    </div>
  );
}

export function WarnText({ children }: { children: ReactNode }) {
  return <p className="rounded-md border border-warn/30 bg-warn/10 px-3 py-2 text-xs text-warn">{children}</p>;
}

/** The project's name above a card's title on a phone. */
export function ProjectLabel({ name }: { name: string | undefined }) {
  return <span className="min-w-0 flex-1 truncate text-[12px] font-semibold tracking-wide text-accent uppercase">{name}</span>;
}

export function DiffStat({
  insertions,
  deletions,
  className,
}: {
  insertions: number;
  deletions: number;
  className?: string;
}) {
  return (
    <span className={clsx("font-mono text-[11px]", className)}>
      <span className="text-added">+{insertions}</span> <span className="text-removed">−{deletions}</span>
    </span>
  );
}

/** Streamed command output that keeps scrolled to the newest line. */
export function LogView({ lines, className }: { lines: LogLine[]; className?: string }) {
  const box = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  useEffect(() => {
    if (box.current && pinned.current) box.current.scrollTop = box.current.scrollHeight;
  }, [lines]);
  return (
    <div
      ref={box}
      onScroll={(e) => {
        const el = e.currentTarget;
        pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < 20;
      }}
      className={clsx(
        "selectable overflow-y-auto rounded-md border border-line p-2 font-mono text-[11px] leading-relaxed",
        className,
      )}
    >
      {lines.map((l, i) => (
        <div
          key={i}
          className={clsx(
            "break-all whitespace-pre-wrap",
            l.stream === "info" && "text-accent",
            l.stream === "stderr" && "text-muted",
            l.stream === "command" && "text-faint",
          )}
        >
          {l.stream === "command" ? `$ ${l.line}` : l.line}
        </div>
      ))}
    </div>
  );
}

/** Marks the default among a list's items, or offers to make an item the default. */
export function YoloBadge() {
  return (
    <span
      className="rounded bg-warn/15 px-1 text-[10px] font-semibold text-warn"
      title="YOLO mode: runs commands and edits without asking"
    >
      YOLO
    </span>
  );
}

export function DefaultMark({
  isDefault,
  onMakeDefault,
  label = kbd("Default · ⌘T"),
}: {
  isDefault: boolean;
  onMakeDefault: () => void;
  label?: string;
}) {
  if (isDefault) {
    return (
      <span className="flex h-6 shrink-0 items-center gap-1 rounded-full bg-accent/15 px-2 text-[11px] font-medium text-accent">
        <Star size={11} className="fill-current" />
        {label}
      </span>
    );
  }
  return (
    <Button variant="ghost" onClick={onMakeDefault} className="h-6 shrink-0 px-2 text-[11px]">
      <Star size={11} />
      Make default
    </Button>
  );
}
