import clsx from "clsx";
import { Check } from "lucide-react";
import { type ReactNode, useRef, useState } from "react";

import { below, FloatingPanel } from "./Floating";

interface MenuItem {
  key?: string;
  label: string;
  icon?: ReactNode;
  checked?: boolean;
  danger?: boolean;
  detail?: ReactNode;
  onSelect: (e: { altKey: boolean }) => void;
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
    <div ref={ref} data-open={anchor ? "" : undefined}>
      {trigger(() => setAnchor((a) => (a ? null : (ref.current?.getBoundingClientRect() ?? null))))}
      {anchor && (
        <FloatingPanel owner={ref} place={below(anchor)} onClose={close}>
          <MenuItems items={items} onDone={close} />
          {note && <div className="mt-1 border-t border-line px-2 pt-1.5 pb-1 text-[11px] text-faint">{note}</div>}
        </FloatingPanel>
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
  return (
    <FloatingPanel key={`${at.x},${at.y}`} place={() => at} onClose={onClose}>
      <MenuItems items={items} onDone={onClose} />
    </FloatingPanel>
  );
}
