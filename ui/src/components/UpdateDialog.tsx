import { ArrowDownToLine, LoaderCircle } from "lucide-react";

import { useUi } from "../lib/store";
import { installUpdate, useUpdates } from "../lib/updates";
import { Dialog } from "./Dialog";
import { Button, ErrorText, InfoText } from "./ui";

/** Offers a release that an automatic check found: update now or skip it. */
export function UpdateDialog({ onClose }: { onClose: () => void }) {
  const { available, status, error } = useUpdates();
  if (!available) return null;
  const skip = () => {
    useUi.setState({ skippedUpdate: available.version });
    onClose();
  };
  return (
    <Dialog
      title={`worki ${available.version} is available`}
      onClose={onClose}
      footer={
        <>
          <Button variant="ghost" onClick={skip} disabled={status !== "idle"}>
            Skip this version
          </Button>
          <InstallUpdateButton />
        </>
      }
    >
      <InfoText>Updating restarts worki. Agents in sandboxes and containers keep running.</InfoText>
      <ErrorText>{error && `The update failed: ${error}`}</ErrorText>
    </Dialog>
  );
}

/** Installs the available release and shows how far the download is. */
export function InstallUpdateButton() {
  const { available, status, progress, error } = useUpdates();
  if (!available) return null;
  const installing = status === "installing";
  return (
    <Button variant="primary" onClick={installUpdate} disabled={status !== "idle"}>
      {installing ? <LoaderCircle size={12} className="animate-spin" /> : <ArrowDownToLine size={12} />}
      {installing
        ? progress !== null
          ? `Updating ${Math.round(progress * 100)}%`
          : "Updating…"
        : error
          ? "Retry update"
          : `Update to ${available.version}`}
    </Button>
  );
}
