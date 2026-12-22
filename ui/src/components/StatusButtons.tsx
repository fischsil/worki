import clsx from "clsx";
import { Coffee } from "lucide-react";

import { useKeepAwake } from "../lib/awake";
import { platform } from "../lib/platform";

export function KeepAwakeButton() {
  const [on, setOn] = useKeepAwake();
  return (
    <button
      onClick={() => setOn(!on)}
      aria-pressed={on}
      title={on ? `Keeping the ${platform.host} awake while agents run. Click to allow sleep.` : `Keep the ${platform.host} awake while agents run`}
      className={clsx(
        "flex size-7 items-center justify-center rounded-md hover:bg-hover",
        on ? "text-accent" : "text-faint hover:text-fg",
      )}
    >
      <Coffee size={14} />
    </button>
  );
}
