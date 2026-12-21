import clsx from "clsx";
import { Bot } from "lucide-react";
import { useId } from "react";

/** A small mark for an agent, picked by the executable its command runs. */
export function AgentIcon({
  command,
  size = 16,
  className,
}: {
  command: string;
  size?: number;
  className?: string;
}) {
  const gradient = useId();
  const props = {
    width: size,
    height: size,
    viewBox: "0 0 16 16",
    "aria-hidden": true,
    className: clsx("shrink-0", className),
  };
  switch (command.trim().split(/\s+/)[0]) {
    case "claude":
      return (
        <svg {...props}>
          <g stroke="#D97757" strokeWidth="1.8" strokeLinecap="round">
            {[0, 45, 90, 135].map((angle) => (
              <line
                key={angle}
                x1="8"
                y1="1.5"
                x2="8"
                y2="14.5"
                transform={`rotate(${angle} 8 8)`}
              />
            ))}
          </g>
        </svg>
      );
    case "codex":
      return (
        <svg {...props} viewBox="0 0 24 24">
          <path
            fill="currentColor"
            d="M22.2819 9.8211a5.9847 5.9847 0 0 0-.5157-4.9108 6.0462 6.0462 0 0 0-6.5098-2.9A6.0651 6.0651 0 0 0 4.9807 4.1818a5.9847 5.9847 0 0 0-3.9977 2.9 6.0462 6.0462 0 0 0 .7427 7.0966 5.98 5.98 0 0 0 .511 4.9107 6.051 6.051 0 0 0 6.5146 2.9001A5.9847 5.9847 0 0 0 13.2599 24a6.0557 6.0557 0 0 0 5.7718-4.2058 5.9894 5.9894 0 0 0 3.9977-2.9001 6.0557 6.0557 0 0 0-.7475-7.0729zm-9.022 12.6081a4.4755 4.4755 0 0 1-2.8764-1.0408l.1419-.0804 4.7783-2.7582a.7948.7948 0 0 0 .3927-.6813v-6.7369l2.02 1.1686a.071.071 0 0 1 .038.052v5.5826a4.504 4.504 0 0 1-4.4945 4.4944zm-9.6607-4.1254a4.4708 4.4708 0 0 1-.5346-3.0137l.142.0852 4.783 2.7582a.7712.7712 0 0 0 .7806 0l5.8428-3.3685v2.3324a.0804.0804 0 0 1-.0332.0615L9.74 19.9502a4.4992 4.4992 0 0 1-6.1408-1.6464zM2.3408 7.8956a4.485 4.485 0 0 1 2.3655-1.9728V11.6a.7664.7664 0 0 0 .3879.6765l5.8144 3.3543-2.0201 1.1685a.0757.0757 0 0 1-.071 0l-4.8303-2.7865A4.504 4.504 0 0 1 2.3408 7.872zm16.5963 3.8558L13.1038 8.364 15.1192 7.2a.0757.0757 0 0 1 .071 0l4.8303 2.7913a4.4944 4.4944 0 0 1-.6765 8.1042v-5.6772a.79.79 0 0 0-.407-.667zm2.0107-3.0231l-.142-.0852-4.7735-2.7818a.7759.7759 0 0 0-.7854 0L9.409 9.2297V6.8974a.0662.0662 0 0 1 .0284-.0615l4.8303-2.7866a4.4992 4.4992 0 0 1 6.6802 4.66zM8.3065 12.863l-2.02-1.1638a.0804.0804 0 0 1-.038-.0567V6.0742a4.4992 4.4992 0 0 1 7.3757-3.4537l-.142.0805L8.704 5.459a.7948.7948 0 0 0-.3927.6813zm1.0976-2.3654l2.602-1.4998 2.6069 1.4998v2.9994l-2.5974 1.4997-2.6067-1.4997Z"
          />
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
          <path
            d="M2 14 8 2l6 12M5 9.5h6"
            stroke={`url(#${gradient})`}
            strokeWidth="1.8"
            fill="none"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      );
    case "grok":
      return (
        <svg {...props}>
          <path
            d="M3 13 13 3M7 3h6v6"
            stroke="currentColor"
            strokeWidth="1.8"
            fill="none"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      );
    case "opencode":
      return (
        <svg {...props}>
          <rect
            x="3"
            y="2"
            width="10"
            height="12"
            rx="1"
            stroke="currentColor"
            strokeWidth="1.8"
            fill="none"
          />
          <rect x="5.5" y="7.5" width="5" height="4" fill="currentColor" />
        </svg>
      );
    default:
      return <Bot size={size} className={clsx("shrink-0", className)} />;
  }
}
