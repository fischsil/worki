import clsx from "clsx";
import { useEffect, useMemo, useState } from "react";

import { type ThemedToken, tokenizer } from "../lib/highlight";

const TEXT = "col-start-1 row-start-1 m-0 min-w-0 whitespace-pre-wrap break-words px-2.5 py-2 font-mono text-[12px] leading-[18px] pointer-coarse:text-[16px] pointer-coarse:leading-6";

/** A text box over a highlighted copy of its text. Both share one scroll area, so they can't drift apart. */
export function YamlEditor({ label, value, onChange }: { label: string; value: string; onChange: (text: string) => void }) {
  const [tokenize, setTokenize] = useState<((text: string) => ThemedToken[][]) | null>(null);
  useEffect(() => {
    let live = true;
    tokenizer("yaml").then(
      (t) => live && setTokenize(() => t),
      (e) => console.warn("highlighting YAML:", e),
    );
    return () => {
      live = false;
    };
  }, []);
  const lines = useMemo(() => tokenize?.(value), [tokenize, value]);

  return (
    <div className="grid min-h-0 flex-1 overflow-y-auto bg-panel">
      <pre aria-hidden className={clsx(TEXT, "pointer-events-none")}>
        {lines?.map((line, i) => (
          <span key={i}>
            {line.map((token, k) => (
              <span key={k} style={{ color: token.color }}>
                {token.content}
              </span>
            ))}
            {"\n"}
          </span>
        )) ?? `${value}\n`}
      </pre>
      <textarea
        aria-label={label}
        autoCapitalize="none"
        autoCorrect="off"
        spellCheck={false}
        className={clsx(TEXT, "resize-none overflow-hidden border-0 bg-transparent text-transparent caret-fg outline-none!")}
        value={value}
        onChange={(e) => onChange(e.target.value)}
      />
    </div>
  );
}
