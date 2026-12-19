import { useBackCloses } from "../lib/back";
import clsx from "clsx";
import { X } from "lucide-react";
import { type ComponentProps, type ReactNode, useContext, useEffect } from "react";

import { EmbeddedDialog, IconButton, SettingsSection } from "./ui";

export function Dialog({
  title,
  info,
  onClose,
  children,
  footer,
  width = 460,
  fullOnPhone,
}: {
  title: string;
  /** What the dialog is for, in a popup next to its title in the Settings window. */
  info?: ReactNode;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
  width?: number;
  fullOnPhone?: boolean;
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
      className={clsx(
        "fixed inset-0 z-50 flex items-start justify-center bg-black/25 pt-[12vh] backdrop-blur-[1px]",
        fullOnPhone && "max-md:pt-0",
      )}
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <div
        role="dialog"
        aria-label={title}
        style={{ width }}
        className={clsx(
          "flex max-h-[76vh] max-w-[calc(100vw-1.5rem)] flex-col overflow-hidden rounded-xl border border-line bg-elevated shadow-2xl",
          fullOnPhone && "max-md:h-full max-md:max-h-none max-md:w-full! max-md:max-w-none max-md:rounded-none max-md:border-0",
        )}
      >
        <div className={clsx("flex items-center justify-between px-4 pt-3.5 pb-2", fullOnPhone && "max-md:pt-safe")}>
          <h2 className="text-[14px] font-semibold">{title}</h2>
          <IconButton label="Close" onClick={onClose}>
            <X size={14} />
          </IconButton>
        </div>
        <div className="flex flex-1 flex-col gap-4 overflow-y-auto px-4 pt-1 pb-4">{children}</div>
        {footer && (
          <div className={clsx("flex justify-end gap-2 border-t border-line px-4 py-3", fullOnPhone && "max-md:pb-safe")}>
            {footer}
          </div>
        )}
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
