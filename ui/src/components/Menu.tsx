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
  const [anchor, setAnchor] = useState<DOMRect | null>(null);
  const ref = useRef<HTMLDivElement>(null);
  const close = () => setAnchor(null);

  return (
    <div ref={ref} className="relative" data-open={anchor ? "" : undefined}>
      {trigger(() => setAnchor((a) => (a ? null : (ref.current?.getBoundingClientRect() ?? null))))}
      {anchor && (
        <FloatingPanel owner={ref} place={(r) => below(anchor, r)} onClose={close}>
          <MenuItems items={items} onDone={close} />
          {note && <div className="mt-1 border-t border-line px-2 pt-1.5 pb-1 text-[11px] text-faint">{note}</div>}
        </FloatingPanel>
      )}
    </div>
  );
}

const GAP = 4;

function below(anchor: DOMRect, r: DOMRect) {
  const fits = anchor.bottom + GAP + r.height <= window.innerHeight - GAP;
  return { x: anchor.right - r.width, y: fits ? anchor.bottom + GAP : anchor.top - GAP - r.height };
}

function clamp(p: { x: number; y: number }, r: DOMRect) {
  return {
    x: Math.max(GAP, Math.min(p.x, window.innerWidth - r.width - GAP)),
    y: Math.max(GAP, Math.min(p.y, window.innerHeight - r.height - GAP)),
  };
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
  return (
    <FloatingPanel place={() => at} onClose={onClose}>
      <MenuItems items={items} onDone={onClose} />
    </FloatingPanel>
  );
}

function FloatingPanel({
  place,
  owner,
  onClose,
  children,
}: {
  place: (r: DOMRect) => { x: number; y: number };
  owner?: RefObject<HTMLElement | null>;
  onClose: () => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ x: number; y: number } | null>(null);
  const close = useRef(onClose);
  close.current = onClose;
  const placeRef = useRef(place);
  placeRef.current = place;

  useLayoutEffect(() => {
    const r = ref.current?.getBoundingClientRect();
    if (r) setPos(clamp(placeRef.current(r), r));
  }, [place]);

  useEffect(() => {
    const dismiss = () => close.current();
    const inside = (t: Node) => ref.current?.contains(t) || owner?.current?.contains(t);
    const outside = (e: MouseEvent) => !inside(e.target as Node) && dismiss();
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
  }, [owner]);

  return createPortal(
    <div
      ref={ref}
      data-overlay
      onClick={(e) => e.stopPropagation()}
      onContextMenu={(e) => e.preventDefault()}
      className="fixed z-50 min-w-48 rounded-lg border border-line bg-elevated p-1 shadow-xl"
      style={pos ? { left: pos.x, top: pos.y } : { left: 0, top: 0, visibility: "hidden" }}
    >
      {children}
    </div>,
    document.body,
  );
}
