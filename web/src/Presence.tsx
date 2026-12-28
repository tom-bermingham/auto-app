/** Soft organic presence mark. */
export function Presence({ small = false }: { small?: boolean }) {
  const size = small ? 22 : 44;
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 44 44"
      fill="none"
      aria-hidden="true"
      style={{ flexShrink: 0, display: "block" }}
    >
      <circle cx="22" cy="22" r="18" fill="#d95128" fillOpacity="0.1" />
      <circle cx="22" cy="22" r="11" fill="#d95128" fillOpacity="0.18" />
      <circle cx="22" cy="22" r="5" fill="#d95128" />
    </svg>
  );
}
