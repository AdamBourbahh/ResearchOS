import type { ReactNode } from "react";

function Svg({ children, size = 14 }: { children: ReactNode; size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      {children}
    </svg>
  );
}

export const SplitRightIcon = () => (
  <Svg><rect x="2" y="2.5" width="12" height="11" rx="1.5" /><path d="M8 2.5v11" /></Svg>
);
export const SplitDownIcon = () => (
  <Svg><rect x="2" y="2.5" width="12" height="11" rx="1.5" /><path d="M2 8h12" /></Svg>
);
export const SidebarIcon = () => (
  <Svg><rect x="2" y="2.5" width="12" height="11" rx="1.5" /><path d="M6 2.5v11" /></Svg>
);
export const CloseIcon = () => (
  <Svg size={12}><path d="M4 4l8 8M12 4l-8 8" /></Svg>
);
export const FolderIcon = () => (
  <Svg><path d="M2 4.5A1.5 1.5 0 0 1 3.5 3h2.6l1.4 1.5h5A1.5 1.5 0 0 1 14 6v5.5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.5z" /></Svg>
);
export const ChevronIcon = () => (
  <Svg size={12}><path d="M4 6l4 4 4-4" /></Svg>
);
export const SunIcon = () => (
  <Svg><circle cx="8" cy="8" r="2.6" /><path d="M8 1.8v1.6M8 12.6v1.6M1.8 8h1.6M12.6 8h1.6M3.6 3.6l1.1 1.1M11.3 11.3l1.1 1.1M3.6 12.4l1.1-1.1M11.3 4.7l1.1-1.1" /></Svg>
);
export const MoonIcon = () => (
  <Svg><path d="M13.2 9.6A5.6 5.6 0 0 1 6.4 2.8a5.6 5.6 0 1 0 6.8 6.8z" /></Svg>
);export const BacklinksIcon = () => (
  <Svg><path d="M6.5 9.5l3-3" /><path d="M9 4.2l.9-.9a2.4 2.4 0 0 1 3.4 3.4l-.9.9" /><path d="M7 11.8l-.9.9a2.4 2.4 0 0 1-3.4-3.4l.9-.9" /></Svg>
);
export const GraphIcon = () => (
  <Svg><circle cx="4" cy="4.5" r="1.6" /><circle cx="12" cy="5.5" r="1.6" /><circle cx="7.5" cy="12" r="1.6" /><path d="M5.4 5.3l4.9.1M5 6l2 4.6M11 7l-2.4 3.7" /></Svg>
);
export const FitIcon = () => (
  <Svg><path d="M2.5 6V2.5H6M10 2.5h3.5V6M13.5 10v3.5H10M6 13.5H2.5V10" /></Svg>
);

export const PinIcon = () => (
  <Svg size={12}><path d="M9.5 2.5l4 4-2 .8-2.2 2.2.4 2.6-1 1-2.6-2.6-3.7 3.7M6.6 4.5l.9-.9 1.3 1.3" /></Svg>
);
export const AgentIcon = () => (
  <Svg><path d="M8 2l1.3 3.4L12.7 6.7 9.3 8 8 11.4 6.7 8 3.3 6.7 6.7 5.4zM12.2 10.6l.5 1.2 1.2.5-1.2.5-.5 1.2-.5-1.2-1.2-.5 1.2-.5z" /></Svg>
);
export const TerminalIcon = () => (
  <Svg><rect x="2" y="3" width="12" height="10" rx="1.5" /><path d="M4.8 6.4l2 1.6-2 1.6M8.4 10h2.8" /></Svg>
);
