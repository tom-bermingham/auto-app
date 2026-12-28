import type { PurposeIconId } from "../api/types";

/** Quiet purpose glyphs — soft strokes, never badges. */
export function PurposeIcon({
  icon,
  size = 14,
}: {
  icon: PurposeIconId;
  size?: number;
}) {
  const common = {
    width: size,
    height: size,
    viewBox: "0 0 16 16",
    fill: "none",
    stroke: "currentColor",
    strokeWidth: 1.35,
    strokeLinecap: "round" as const,
    strokeLinejoin: "round" as const,
    "aria-hidden": true as const,
  };
  switch (icon) {
    case "table":
      return (
        <svg {...common}>
          <rect x="2.5" y="3" width="11" height="10" rx="1.5" />
          <path d="M2.5 6.5h11M2.5 10h11M6.5 3v10" />
        </svg>
      );
    case "fetch":
      return (
        <svg {...common}>
          <path d="M8 2.5v8.5" />
          <path d="M4.5 8 8 11.5 11.5 8" />
          <path d="M3 13.5h10" />
        </svg>
      );
    case "transform":
      return (
        <svg {...common}>
          <path d="M3 5h7.5" />
          <path d="M8.5 2.5 11.5 5 8.5 7.5" />
          <path d="M13 11H5.5" />
          <path d="M7.5 8.5 4.5 11 7.5 13.5" />
        </svg>
      );
    case "publish":
      return (
        <svg {...common}>
          <circle cx="8" cy="8" r="2.25" />
          <path d="M8 2.5v2.25M8 11.25v2.25M2.5 8h2.25M11.25 8h2.25" />
          <path d="M4.1 4.1l1.6 1.6M10.3 10.3l1.6 1.6M11.9 4.1l-1.6 1.6M5.7 10.3l-1.6 1.6" />
        </svg>
      );
    case "form":
      return (
        <svg {...common}>
          <rect x="3" y="2.5" width="10" height="11" rx="1.5" />
          <path d="M5.5 6h5M5.5 8.75h5M5.5 11.5h3" />
        </svg>
      );
    case "ai":
      return (
        <svg {...common}>
          <path d="M8 2.5 9.6 6.4 13.5 8 9.6 9.6 8 13.5 6.4 9.6 2.5 8 6.4 6.4Z" />
        </svg>
      );
    case "search":
      return (
        <svg {...common}>
          <circle cx="7" cy="7" r="3.75" />
          <path d="M10 10.25 13.25 13.5" />
        </svg>
      );
    case "timer":
      return (
        <svg {...common}>
          <circle cx="8" cy="8.5" r="5" />
          <path d="M8 8.5V5.75M8 3V2M6.25 2.75h3.5" />
        </svg>
      );
  }
}
