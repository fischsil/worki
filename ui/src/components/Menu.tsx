import clsx from "clsx";
import { createPortal } from "react-dom";
import { Check } from "lucide-react";
import { type ReactNode, type RefObject, useEffect, useLayoutEffect, useRef, useState } from "react";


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
        "flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[13px] hover:bg-accent hover:text-accent-fg pointer-coarse:min-h-12 pointer-coarse:text-[15px]",
        item.danger && "text-removed",
      )}
    >
      <span className="flex w-4 justify-center">{item.icon}</span>
      <span className="flex-1 whitespace-nowrap">{item.label}</span>
      {item.detail && <span className="shrink-0 text-[11px] opacity-60 pointer-coarse:hidden">{item.detail}</span>}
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
