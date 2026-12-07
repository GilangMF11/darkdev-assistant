// ponytail: single compact inline SVG map for dynamic file tree & project switcher icons (no external icon library)
const svg = (sizeClass: string, body: string): string =>
  `<svg class="${sizeClass} shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${body}</svg>`;

export const STUDIO_ICONS = {
  chevronRight: svg("h-3 w-3", '<path d="m9 18 6-6-6-6"/>'),
  chevronDown: svg("h-3 w-3", '<path d="m6 9 6 6 6-6"/>'),
  folder: svg(
    "h-3.5 w-3.5",
    '<path d="M3 6a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/>'
  ),
  folderOpen: svg(
    "h-3.5 w-3.5",
    '<path d="m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2"/>'
  ),
  file: svg(
    "h-3.5 w-3.5",
    '<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/>'
  ),
  externalWindow: svg(
    "h-3.5 w-3.5",
    '<path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>'
  ),
  trash: svg(
    "h-3.5 w-3.5",
    '<path d="M3 6h18"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/><path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>'
  ),
  check: svg("h-3.5 w-3.5", '<path d="M20 6 9 17l-5-5"/>'),
  plus: svg("h-3.5 w-3.5", '<path d="M5 12h14"/><path d="M12 5v14"/>'),
  window: svg(
    "h-3.5 w-3.5",
    '<rect width="18" height="16" x="3" y="4" rx="2"/><path d="M3 9h18"/>'
  ),
} as const;
