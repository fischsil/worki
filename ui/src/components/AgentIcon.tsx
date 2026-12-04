import clsx from "clsx";
import { Bot } from "lucide-react";
import { useId } from "react";

/** A small mark for an agent, picked by the executable its command runs. */
export function AgentIcon({ command, size = 14, className }: { command: string; size?: number; className?: string }) {
  const gradient = useId();
  const props = { width: size, height: size, viewBox: "0 0 16 16", "aria-hidden": true, className: clsx("shrink-0", className) };
  switch (command.trim().split(/\s+/)[0]) {
    case "claude":
      return (
        <svg {...props}>
          <g stroke="#D97757" strokeWidth="1.8" strokeLinecap="round">
            {[0, 45, 90, 135].map((angle) => (
              <line key={angle} x1="8" y1="1.5" x2="8" y2="14.5" transform={`rotate(${angle} 8 8)`} />
            ))}
          </g>
        </svg>
      );
    case "codex":
      return (
        <svg {...props}>
          <rect x="1" y="1" width="14" height="14" rx="4" fill="currentColor" />
          <path d="M4.5 5.5 7 8l-2.5 2.5M8.5 10.5h3" stroke="var(--panel)" strokeWidth="1.5" fill="none" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
      );
    case "agy":
      return (
        <svg {...props}>
          <defs>
            <linearGradient id={gradient} x1="0" y1="1" x2="1" y2="0">
              <stop offset="0" stopColor="#4285F4" />
              <stop offset="0.5" stopColor="#9B72CB" />
              <stop offset="1" stopColor="#D96570" />
            </linearGradient>
          </defs>
          <path d="M2 14 8 2l6 12M5 9.5h6" stroke={`url(#${gradient})`} strokeWidth="1.8" fill="none" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
      );
    default:
      return <Bot size={size} className={clsx("shrink-0", className)} />;
  }
}
